import "server-only";

// Stays under the 10 seconds Docker waits between SIGTERM and SIGKILL.
export const FLUSH_TIMEOUT = 5_000;

const flushes: (() => Promise<unknown>)[] = [];

// On SIGTERM or SIGINT, Next.js finishes the open requests and then calls
// process.exit, which would drop what has not been sent yet, and it offers no
// hook in between. So once a signal arrives, the first process.exit waits for
// every registered flush, for at most FLUSH_TIMEOUT in total.
export function flushBeforeExit(flush: () => Promise<unknown>): void {
  flushes.push(flush);

  if (flushes.length > 1) {
    return;
  }

  let armed = false;

  const arm = () => {
    if (armed) {
      return;
    }

    armed = true;
    const exit = process.exit;

    process.exit = ((code?: number) => {
      process.exit = exit;
      const timeout = new Promise((resolve) => setTimeout(resolve, FLUSH_TIMEOUT));
      const flushed = Promise.allSettled(flushes.map((run) => run()));
      void Promise.race([flushed, timeout]).finally(() => exit(code));
    }) as typeof process.exit;
  };

  process.on("SIGTERM", arm);
  process.on("SIGINT", arm);
}
