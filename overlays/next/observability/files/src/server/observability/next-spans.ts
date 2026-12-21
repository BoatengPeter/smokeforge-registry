import "server-only";
import { type Attributes, type Context, type Link, type SpanKind, trace, TraceFlags } from "@opentelemetry/api";
import { type Sampler, SamplingDecision, type SamplingResult, type Span, type SpanProcessor } from "@opentelemetry/sdk-trace";

// Next.js emits spans of its own once an SDK is installed. They keep their
// older attribute names (http.method, http.target, http.url); only what must
// never be exported is taken out here: probes, and query strings.

// Drops every span of a request to a probe route. The first Next.js span of a
// request carries http.target; the spans below it follow their parent, whatever
// the configured sampler would say.
export class ProbeFilter implements Sampler {
  constructor(
    private readonly sampler: Sampler,
    private readonly probes: readonly string[],
  ) {}

  shouldSample(
    context: Context,
    traceId: string,
    name: string,
    kind: SpanKind,
    attributes: Attributes,
    links: Link[],
  ): SamplingResult {
    const parent = trace.getSpanContext(context);
    const droppedParent = parent && !parent.isRemote && !(parent.traceFlags & TraceFlags.SAMPLED);
    const target = attributes["http.target"];

    if (droppedParent || (typeof target === "string" && this.probes.includes(pathOf(target)))) {
      return { decision: SamplingDecision.NOT_RECORD };
    }

    return this.sampler.shouldSample(context, traceId, name, kind, attributes, links);
  }

  toString(): string {
    return `ProbeFilter{${this.sampler.toString()}}`;
  }
}

function pathOf(target: string): string {
  const path = withoutQuery(target);

  return path.length > 1 && path.endsWith("/") ? path.slice(0, -1) : path;
}

function withoutQuery(value: string): string {
  return value.replace(/\?\S*/, "");
}

// Query strings can hold tokens and personal data. Next.js puts them in
// http.target, http.url, and the name of its fetch spans.
export class QueryStringRemover implements SpanProcessor {
  onStart(span: Span): void {
    for (const key of ["http.target", "http.url"]) {
      const value = span.attributes[key];

      if (typeof value === "string") {
        span.setAttribute(key, withoutQuery(value));
      }
    }

    span.updateName(withoutQuery(span.name));
  }

  onEnd(): void {}

  async forceFlush(): Promise<void> {}

  async shutdown(): Promise<void> {}
}
