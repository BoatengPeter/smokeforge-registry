import "server-only";
import { monitorEventLoopDelay, performance } from "node:perf_hooks";
import type { Meter } from "@opentelemetry/api";

const NANOSECONDS = 1e9;

type Delay = ReturnType<typeof monitorEventLoopDelay>;

const DELAYS: Record<string, (delay: Delay) => number> = {
  min: (delay) => delay.min,
  max: (delay) => delay.max,
  mean: (delay) => delay.mean,
  stddev: (delay) => delay.stddev,
  p50: (delay) => delay.percentile(50),
  p90: (delay) => delay.percentile(90),
  p99: (delay) => delay.percentile(99),
};

// The semantic-convention Node.js runtime metrics that show saturation: how
// late the event loop runs its timers, and how busy it is. Each export covers
// the time since the previous one.
export function observeEventLoop(meter: Meter): void {
  const delay = monitorEventLoopDelay({ resolution: 10 });
  delay.enable();
  let previous = performance.eventLoopUtilization();

  const delays = Object.entries(DELAYS).map(([name, read]) => ({
    read,
    gauge: meter.createObservableGauge(`nodejs.eventloop.delay.${name}`, {
      unit: "s",
      description: `Event loop delay (${name}).`,
    }),
  }));
  const utilization = meter.createObservableGauge("nodejs.eventloop.utilization", {
    unit: "1",
    description: "Share of the time the event loop was busy, from 0 to 1.",
  });

  meter.addBatchObservableCallback(
    (result) => {
      if (delay.count > 0) {
        for (const { gauge, read } of delays) {
          result.observe(gauge, read(delay) / NANOSECONDS);
        }

        delay.reset();
      }

      const current = performance.eventLoopUtilization();
      result.observe(utilization, performance.eventLoopUtilization(current, previous).utilization);
      previous = current;
    },
    [...delays.map(({ gauge }) => gauge), utilization],
  );
}
