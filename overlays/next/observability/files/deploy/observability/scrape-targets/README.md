# Scrape targets

The local collector scrapes every target listed in a `*.yaml` file in this
folder, and rereads the folder every 30 seconds. The files use Prometheus's
file-based service discovery format:

```yaml
- targets: ["postgres-exporter:9187"]
  labels:
    job: postgres
```

Always set `job`: it becomes the service name. A target must be reachable from
the `otel-lgtm` container. This folder is for infrastructure exporters; the app
itself pushes its metrics over OTLP and has no endpoint to scrape.
