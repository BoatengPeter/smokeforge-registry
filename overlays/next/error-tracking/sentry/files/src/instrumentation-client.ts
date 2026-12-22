// Runs in the browser before the app does. Without NEXT_PUBLIC_SENTRY_DSN the
// Sentry client is never downloaded.
const dsn = process.env.NEXT_PUBLIC_SENTRY_DSN;

if (dsn) {
  // The client loads after the page. What fails before that is kept for it.
  const early: unknown[] = [];
  const onError = (event: ErrorEvent) => early.push(event.error ?? event.message);
  const onRejection = (event: PromiseRejectionEvent) => early.push(event.reason);
  addEventListener("error", onError);
  addEventListener("unhandledrejection", onRejection);

  void import("@/lib/error-tracking/browser").then(({ startBrowserErrorTracking }) => {
    removeEventListener("error", onError);
    removeEventListener("unhandledrejection", onRejection);
    startBrowserErrorTracking(dsn, early);
  });
}
