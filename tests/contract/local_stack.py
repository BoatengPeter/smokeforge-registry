"""Checks that a generated app's telemetry arrives in a real grafana/otel-lgtm,
started from the app's own compose files by verify-local-stack.sh. Everything is
read through Grafana, the only query port the compose service publishes.

Usage: local_stack.py [OPTIONS] PROJECT GRAFANA_URL OTLP_URL PORT -- COMMAND...

PROJECT is the generated project the stack runs from, and COMMAND starts the app on
PORT (HTTP_PORT and PORT). The script checks that:
  - every rule file in deploy/observability/rules is loaded and evaluates, and
    every dashboard in deploy/observability/dashboards is provisioned;
  - a request's trace is in Tempo under the incoming trace ID, with the app's
    server span, and the request's log line carries that trace ID;
  - http.server.request.duration is in Prometheus with the route pattern, and
    the SLO rules turn it into error ratios;
  - every dashboard query is valid, and the panels the app must fill have data.

Options:
  --service NAME      the service.name the app reports.
  --app DIRECTORY     where COMMAND runs.
  --probe PATH        tells when the app is ready.
  --request METHOD PATH
                      a request that answers 2xx; its path is its route pattern.
  --body JSON         the body of that request.
  --saturation TITLE  a saturation panel this stack must fill; repeatable.
  --backup            the project has a backup feature, its exporter runs, and its
                      archive_command fails: the exporter's metrics must arrive
                      and PostgresWALArchiveFailing must fire.
"""

import argparse
import json
import os
import pathlib
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

# Every wait ends as soon as its condition holds. The slowest path is an alert:
# archiver retry, 15 s scrape, 30 s rule evaluation.
WAIT = 150.0

split = sys.argv.index("--")
parser = argparse.ArgumentParser()
parser.add_argument("--service", required=True)
parser.add_argument("--app", type=pathlib.Path, required=True)
parser.add_argument("--probe", default="/healthz")
parser.add_argument("--request", nargs=2, metavar=("METHOD", "PATH"), required=True)
parser.add_argument("--body")
parser.add_argument("--saturation", action="append", default=[])
parser.add_argument("--backup", action="store_true")
parser.add_argument("project", type=pathlib.Path)
parser.add_argument("grafana")
parser.add_argument("otlp")
parser.add_argument("port", type=int)
options = parser.parse_args(sys.argv[1:split])
COMMAND = sys.argv[split + 1 :]
MONITORING = options.project / "deploy/observability"
problems = []


def fetch(url, method="GET", body=None, headers=None):
    request = urllib.request.Request(url, method=method, data=body, headers=headers or {})
    with urllib.request.urlopen(request, timeout=10) as response:
        return response.status, response.read()


def grafana(path, **parameters):
    query = f"?{urllib.parse.urlencode(parameters)}" if parameters else ""
    return json.loads(fetch(f"{options.grafana}{path}{query}", headers={"Accept": "application/json"})[1])


def prometheus(path, **parameters):
    return grafana(f"/api/datasources/proxy/uid/prometheus/api/v1/{path}", **parameters)["data"]


def series(expression):
    return prometheus("query", query=expression)["result"]


def eventually(name, probe):
    """Returns the first truthy result of probe, or records a problem."""
    deadline = time.monotonic() + WAIT
    failure = "nothing"
    while time.monotonic() < deadline:
        try:
            result = probe()
            if result:
                return result
        except (urllib.error.URLError, OSError, KeyError, ValueError) as error:
            failure = repr(error)
        time.sleep(1)
    problems.append(f"{name}: gave up after {WAIT:.0f}s, last saw {failure}")
    return None


def start_app(log):
    process = subprocess.Popen(
        COMMAND,
        cwd=options.app,
        stdout=log,
        stderr=log,
        start_new_session=True,
        env={
            **os.environ,
            "APP_ENV": "staging",
            "HOSTNAME": "127.0.0.1",
            "HTTP_PORT": str(options.port),
            "PORT": str(options.port),
            "OTEL_SERVICE_NAME": options.service,
            "OTEL_EXPORTER_OTLP_ENDPOINT": options.otlp,
            "OTEL_METRIC_EXPORT_INTERVAL": "2000",
        },
    )
    for _ in range(150):
        try:
            if fetch(f"http://127.0.0.1:{options.port}{options.probe}")[0] == 200:
                return process
        except OSError:
            pass
        if process.poll() is not None:
            break
        time.sleep(0.2)
    stop_app(process)
    log.seek(0)
    sys.exit(f"the app did not become ready:\n{log.read()[-3000:]}")


def stop_app(process):
    if process.poll() is None:
        process.send_signal(signal.SIGTERM)
    try:
        process.wait(timeout=15)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)


def send(trace_id):
    method, path = options.request
    headers = {"traceparent": f"00-{trace_id}-00f067aa0ba902b7-01", "Content-Type": "application/json"}
    body = options.body.encode() if options.body else None
    return fetch(f"http://127.0.0.1:{options.port}{path}", method, body, headers)[0]


def keep_sending(stopped):
    """Steady traffic: rates over a short window need it for as long as we look."""
    while not stopped.wait(1):
        try:
            send(uuid.uuid4().hex)
        except OSError as error:
            problems.append(f"steady traffic: {error!r}")
            return


def rules():
    """Every shipped rule file is loaded, and every rule evaluates."""
    wanted = {path.name for path in (MONITORING / "rules").glob("*.yaml")}

    def loaded():
        groups = prometheus("rules")["groups"]
        found = {group["file"].rsplit("/", 1)[-1] for group in groups}
        checked = [rule for group in groups for rule in group["rules"]]
        if wanted <= found and all(rule["health"] == "ok" for rule in checked):
            return sorted(rule["name"] for rule in checked if rule["type"] == "alerting")
        raise ValueError(f"files {sorted(found)}, failing {[r for r in checked if r['health'] == 'err']}")

    return eventually(f"rule files {sorted(wanted)}", loaded)


def shipped_dashboards():
    return [json.loads(path.read_text()) for path in sorted((MONITORING / "dashboards").glob("*.json"))]


def dashboards():
    def provisioned():
        found = {entry["uid"]: entry["title"] for entry in grafana("/api/search", type="dash-db")}
        missing = [d["title"] for d in shipped_dashboards() if d["uid"] not in found]
        if missing:
            raise ValueError(f"missing {missing}")
        return [d["title"] for d in shipped_dashboards()]

    return eventually("dashboards", provisioned)


def trace(trace_id):
    """The app's server span is in Tempo, under the trace ID the caller sent."""

    def stored():
        found = grafana(f"/api/datasources/proxy/uid/tempo/api/v2/traces/{trace_id}")
        batches = found.get("trace", found).get("resourceSpans", [])
        for batch in batches:
            resource = {a["key"]: a["value"].get("stringValue") for a in batch["resource"]["attributes"]}
            for span in (span for scope in batch["scopeSpans"] for span in scope["spans"]):
                attributes = {a["key"]: a["value"] for a in span.get("attributes", [])}
                if (
                    resource.get("service.name") == options.service
                    and span["kind"] == "SPAN_KIND_SERVER"
                    and attributes.get("http.request.method", {}).get("stringValue") == options.request[0]
                ):
                    return span["name"]
        return None

    return eventually(f"trace {trace_id}", stored)


def duration():
    method, route = options.request
    labels = f'job="{options.service}", http_request_method="{method}", http_route="{route}"'

    def stored():
        count = series(f"http_server_request_duration_seconds_count{{{labels}}}")
        bucket = series(f'http_server_request_duration_seconds_bucket{{{labels}, le="0.5"}}')
        return bucket and count and float(count[0]["value"][1]) >= 1

    return eventually("http.server.request.duration", stored)


def error_ratios():
    def recorded():
        found = series(f'slo:error_ratio:rate5m{{job="{options.service}"}}')
        ratios = {entry["metric"]["slo"]: float(entry["value"][1]) for entry in found}
        return ratios if set(ratios) == {"availability", "latency"} else None

    ratios = eventually("SLO error ratios", recorded)
    if ratios and ratios["availability"] != 0:
        problems.append(f"SLO error ratios: {ratios}, but no request failed")
    return ratios is not None


def panels(entries):
    for panel in entries:
        yield panel
        yield from panels(panel.get("panels", []))


def queries(dashboard):
    """(panel title, PromQL) with the dashboard's variables filled in."""
    for panel in panels(dashboard["panels"]):
        for target in panel.get("targets", []):
            # Grafana's value for a 1m minimum interval: four times that.
            expression = target["expr"].replace("$__rate_interval", "4m").replace("$__range", "1h")
            yield panel["title"], re.sub(r"\$\{?job\}?", options.service, expression)


def panel_data():
    """Every query is valid; returns the titles of the panels with data."""
    filled = {}
    for dashboard in shipped_dashboards():
        for title, expression in queries(dashboard):
            try:
                found = series(expression)
            except urllib.error.HTTPError as error:
                problems.append(f"{dashboard['title']} / {title}: {error.read().decode()[:300]}")
                continue
            data = any(entry["value"][1] != "NaN" for entry in found)
            key = (dashboard["title"], title)
            filled[key] = filled.get(key, False) or data
    return filled


def filled_panels():
    needed = {
        (d["title"], panel["title"])
        for d in shipped_dashboards()
        for panel in panels(d["panels"])
        if panel.get("targets")
        and (d["uid"] != "golden-signals" or not panel["title"].startswith("Saturation"))
        and (options.backup or d["uid"] != "postgres-backup")
    }
    needed |= {("Golden signals", title) for title in options.saturation}

    def complete():
        known = len(problems)
        filled = panel_data()
        if len(problems) > known:
            return filled
        empty = sorted(key for key in needed if not filled.get(key))
        if empty:
            raise ValueError(f"no data in {empty}")
        return filled

    filled = eventually("dashboard panels", complete)
    return sorted(" / ".join(key) for key, data in (filled or {}).items() if data)


def backup():
    """The exporter's metrics come through the scrape-target drop-in."""
    archiver = eventually(
        "archiver metrics",
        lambda: series('{__name__=~"pg_stat_archiver_failed_count(_total)?", job="postgres"}'),
    )
    firing = eventually(
        "PostgresWALArchiveFailing",
        lambda: series('ALERTS{alertname="PostgresWALArchiveFailing", alertstate="firing", severity="critical"}'),
    )
    return {"metric": archiver and archiver[0]["metric"]["__name__"], "alert fires": bool(firing)}


def main():
    summary = {"alerts": rules(), "dashboards": dashboards()}
    trace_id = uuid.uuid4().hex
    with tempfile.TemporaryFile("w+") as log:
        app = start_app(log)
        stopped, traffic = threading.Event(), None
        try:
            if send(trace_id) >= 300:
                problems.append("the request failed")
            summary["server span"] = trace(trace_id)
            traffic = threading.Thread(target=keep_sending, args=(stopped,))
            traffic.start()
            summary["http.server.request.duration"] = bool(duration())
            summary["SLO error ratios"] = error_ratios()
            if options.backup:
                summary["backup"] = backup()
            summary["panels with data"] = filled_panels()
            summary["metric names"] = sorted(
                {entry["metric"]["__name__"] for entry in series(f'{{job=~"{options.service}|postgres", __name__!~"slo:.*|.*_bucket"}}')}
            )
        finally:
            stopped.set()
            if traffic:
                traffic.join()
            stop_app(app)
        log.seek(0)
        lines = [line for line in log if trace_id in line and '"http request"' in line]
        summary["trace ID on the request log line"] = len(lines) == 1
        if len(lines) != 1:
            problems.append(f"{len(lines)} request log lines carry the trace ID, want 1")
    print(json.dumps(summary, indent=2))
    if problems:
        sys.exit("\n".join(problems))


main()
