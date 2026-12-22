// Runs once when the Next.js server starts: records each connection's peer
// address for client.address (see src/server/client-address.ts), checks the
// log settings, and writes the startup and shutdown lines (see
// src/server/lifecycle.ts).
export async function register() {
  if (process.env.NEXT_RUNTIME !== "nodejs") {
    return;
  }

  const { trackPeerAddresses } = await import("@/server/client-address");
  trackPeerAddresses();

  const { startLifecycleLogging } = await import("@/server/lifecycle");
  await startLifecycleLogging();
}

// smokeforge:anchor instrumentation-hooks
