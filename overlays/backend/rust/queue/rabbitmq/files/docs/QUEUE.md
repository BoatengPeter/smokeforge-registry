# RabbitMQ queue

The Rust queue uses durable RabbitMQ queues, a JSON job envelope, a worker
registry, and a heartbeat scheduler.

```bash
make queue-up
make worker
make scheduler
```

Jobs are acknowledged after successful handling. Failed jobs are republished to
1s, 5s, and 30s retry queues with an incremented attempt count. After
`RABBITMQ_MAX_RETRIES` attempts they are dead-lettered. Compression and dedupe
overlays can be added after the queue core.

## Telemetry

With the `observability` feature these calls are traced. [OBSERVABILITY.md](OBSERVABILITY.md)
lists the spans, attributes, and metrics under "RabbitMQ jobs and the scheduler".

The API, the worker, and the scheduler share one `service.name` by default. Set
`OTEL_SERVICE_NAME` per process (for example `myapp-worker`) to tell them apart
in traces and metrics.

The worker and the scheduler stop on Ctrl+C or SIGTERM. The worker first finishes
the job it is on, then both export what is pending.
