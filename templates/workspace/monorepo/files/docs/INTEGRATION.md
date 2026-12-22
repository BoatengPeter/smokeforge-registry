# Integration

## API contract

When an API is selected, it owns:

- authentication and authorization;
- persistence and migrations;
- error and problem-detail responses;
- server-side configuration and secrets.

Clients consume the same contract through their own networking layer. Shared
behavior belongs in `docs/` or the API contract, not in copied root code.

## Client wiring

- Web uses same-origin BFF routes where applicable.
- Desktop keeps API access and refresh tokens in the trusted main process.
- Android and iOS keep tokens in platform secure storage.
- API-less workspaces are standalone clients and do not claim a server contract.

## One trace across web and API

With the `observability` feature, the web server and the API export OpenTelemetry
traces, and server-side fetches from the web app to its configured API carry
`traceparent`, so one request through the web app is one trace. No other origin
receives it, and clients are not traced. Give both apps the same
`OTEL_EXPORTER_OTLP_ENDPOINT` and different `OTEL_SERVICE_NAME` values; each
app's `docs/OBSERVABILITY.md` lists its settings.

Run one local Grafana stack for both, from either app's directory:
`docker compose -f compose.observability.yaml up -d`. It is for development only.

## Cross-client changes

Update every affected app guide and the root `CONTEXT-MAP.md` when a change
crosses client boundaries. Keep platform-specific implementation details in the
app docs.
