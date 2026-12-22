# Search

Meilisearch provides a public `GET /api/v1/search?q=...&limit=20&offset=0`
endpoint. Applications index documents through `search::Meilisearch::upsert`
and `delete`; there is no document CRUD endpoint.

Only public documents belong in the configured index. The API returns `503`
when Meilisearch is unavailable and an empty result when the index does not exist.

```mermaid
sequenceDiagram
    participant App as Domain code
    participant API as Rust API
    participant Meili as Meilisearch
    participant Client as Public client
    App->>API: upsert/delete indexed documents
    API->>Meili: POST documents
    Client->>API: GET /api/v1/search?q=...
    API->>Meili: POST /indexes/documents/search
    Meili-->>API: hits + metadata
    API-->>Client: timed search results
```

## Telemetry

With the `observability` feature these calls are traced. [OBSERVABILITY.md](OBSERVABILITY.md)
lists the spans, attributes, and metrics under "Meilisearch".
