/** @jest-environment node */

import diagnostics from "node:diagnostics_channel";
import { clientAddress, peerAddress, peerProtocol, trackPeerAddresses } from "@/server/client-address";

function publish(headers: Record<string, string>, remoteAddress: string) {
  const request = { headers: { ...headers }, httpVersion: "1.1" };
  diagnostics.channel("http.server.request.start").publish({ request, socket: { remoteAddress } });

  return new Headers(request.headers);
}

describe("client address", () => {
  beforeAll(() => trackPeerAddresses());

  it("records the socket peer and overwrites a value the client sent", () => {
    const headers = publish({ "x-peer-address": "203.0.113.9" }, "::ffff:192.0.2.5");

    expect(peerAddress(headers)).toBe("192.0.2.5");
  });

  it("records the connection's protocol and ignores what the client claims", () => {
    const headers = publish({ "x-peer-protocol": "https/9", "x-forwarded-proto": "https" }, "192.0.2.5");

    expect(peerProtocol(headers)).toEqual({ scheme: "http", version: "1.1" });
  });

  it("ignores X-Forwarded-For from an untrusted peer", () => {
    const headers = publish({ "x-forwarded-for": "198.51.100.7" }, "192.0.2.5");

    expect(clientAddress(headers, [])).toBe("192.0.2.5");
  });

  it("takes the nearest untrusted hop behind trusted proxies", () => {
    const headers = publish({ "x-forwarded-for": "1.1.1.1, 198.51.100.7, 10.0.0.9" }, "10.0.0.2");

    expect(clientAddress(headers, ["10.0.0.0/8"])).toBe("198.51.100.7");
  });

  it("falls back to the peer when the forwarded value is not an address", () => {
    const headers = publish({ "x-forwarded-for": "nonsense" }, "10.0.0.2");

    expect(clientAddress(headers, ["10.0.0.0/8"])).toBe("10.0.0.2");
  });
});
