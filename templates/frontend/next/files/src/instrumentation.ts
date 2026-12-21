// Runs once when the Next.js server starts: checks the log settings and
// writes the startup and shutdown lines (see src/server/lifecycle.ts).
export async function register() {
  if (process.env.NEXT_RUNTIME !== "nodejs") {
    return;
  }

  const { startLifecycleLogging } = await import("@/server/lifecycle");
  await startLifecycleLogging();
}
