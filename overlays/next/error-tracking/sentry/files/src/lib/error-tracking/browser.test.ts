import * as Sentry from "@sentry/browser";
import { browserOptions } from "@/lib/error-tracking/browser";

const PLANTED = "planted-credential-value";

it("reports an uncaught error without the query string, secrets, or a made-up trace", async () => {
  process.env.NEXT_PUBLIC_APP_ENV = "staging";
  process.env.NEXT_PUBLIC_APP_VERSION = "1.2.3";
  history.replaceState(null, "", `/reset?token=${PLANTED}#${PLANTED}`);
  const sent: Sentry.ErrorEvent[] = [];
  const kinds: string[] = [];
  Sentry.init({
    ...browserOptions("https://key@sentry.example/1"),
    transport: () => ({
      send: async ([, items]) => {
        for (const [header, payload] of items) {
          kinds.push(header.type);
          sent.push(payload as Sentry.ErrorEvent);
        }

        return {};
      },
      flush: async () => true,
    }),
  });
  Sentry.setContext("form", { step: 2, PassWord: PLANTED });

  const error = new Error("no form");
  window.dispatchEvent(new ErrorEvent("error", { error, message: error.message }));
  await Sentry.flush();

  expect(kinds).toEqual(["event"]);
  expect(sent[0]).toMatchObject({
    environment: "staging",
    release: "1.2.3",
    request: { url: "http://localhost/reset" },
    contexts: { form: { step: 2, PassWord: "[REDACTED]" } },
  });
  expect(sent[0].contexts).not.toHaveProperty("trace");
  expect(JSON.stringify(sent[0])).not.toContain(PLANTED);
});
