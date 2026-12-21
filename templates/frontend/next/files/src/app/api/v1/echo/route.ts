import { metrics, SpanStatusCode, trace } from "@opentelemetry/api";
import { z } from "zod";
import { withApi } from "@/lib/api/handler";
import { jsonOk } from "@/lib/api/response";
import { parseJson } from "@/lib/api/validation";

const echoSchema = z.object({
  message: z
    .string()
    .trim()
    .min(1, "Message is required.")
    .max(200, "Message must be 200 characters or fewer."),
});

// The worked example of a custom span and a business metric: see "Telemetry"
// in CONTEXT.md. Both do nothing without the observability feature.
const tracer = trace.getTracer("app");
const echoCalls = metrics.getMeter("app").createCounter("app.echo.calls", {
  unit: "{call}",
  description: "Echo calls, by outcome (success or failure).",
});

export const POST = withApi("/api/v1/echo", async (request) => {
  const input = await parseJson(request, echoSchema);

  return jsonOk({ message: await echo(input.message) });
});

async function echo(message: string): Promise<string> {
  return tracer.startActiveSpan("echo", async (span) => {
    let outcome = "failure";

    try {
      const result = message; // Your application call goes here.
      outcome = "success";

      return result;
    } catch (error) {
      span.recordException(error instanceof Error ? error : String(error));
      span.setStatus({ code: SpanStatusCode.ERROR, message: "echo failed" });

      throw error;
    } finally {
      echoCalls.add(1, { outcome });
      span.end();
    }
  });
}
