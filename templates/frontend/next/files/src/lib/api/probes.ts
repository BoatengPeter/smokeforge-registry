// Health and readiness routes, as their folders spell them. withApi leaves a
// route marked { probe: true } out of traces, metrics, and the request log;
// this list lets the observability feature drop the spans Next.js itself emits
// for them. src/app/api/routes.test.ts keeps the two in step.
export const PROBE_ROUTES = ["/api/health"];
