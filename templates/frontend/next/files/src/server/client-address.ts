import "server-only";
import diagnostics from "node:diagnostics_channel";
import type { IncomingMessage } from "node:http";
import { BlockList, isIP } from "node:net";

// Next.js gives Route Handlers no socket, and it sets X-Forwarded-For to the
// peer only when the client sent none, so a Route Handler cannot tell a real
// peer from a forged header. trackPeerAddresses (run once from
// src/instrumentation.ts) records each connection's peer in PEER_HEADER as the
// request arrives, overwriting anything the client sent, so clientAddress can
// apply TRUSTED_PROXIES the way the Go and Rust APIs do.
export const PEER_HEADER = "x-peer-address";
// The connection's scheme and HTTP version ("http/1.1"), recorded the same way
// for telemetry.
const PROTOCOL_HEADER = "x-peer-protocol";

const TRACKING = Symbol.for("app.peer-address-tracking");

type RequestStart = {
  request: Pick<IncomingMessage, "headers"> & { httpVersion?: string };
  socket: { remoteAddress?: string; encrypted?: boolean };
};

type Tracked = typeof globalThis & { [TRACKING]?: boolean };

export function trackPeerAddresses(): void {
  const scope = globalThis as Tracked;

  if (scope[TRACKING]) {
    return;
  }

  diagnostics.subscribe("http.server.request.start", (message) => {
    const { request, socket } = message as RequestStart;
    const peer = canonical(socket.remoteAddress);

    if (peer) {
      request.headers[PEER_HEADER] = peer;
    } else {
      delete request.headers[PEER_HEADER];
    }

    request.headers[PROTOCOL_HEADER] = `${socket.encrypted ? "https" : "http"}/${request.httpVersion ?? ""}`;
  });
  scope[TRACKING] = true;
}

// The connection's peer, or undefined when tracking is off and the header
// could have come from the client.
export function peerAddress(headers: Pick<Headers, "get">): string | undefined {
  if (!(globalThis as Tracked)[TRACKING]) {
    return undefined;
  }

  return canonical(headers.get(PEER_HEADER) ?? undefined);
}

// How the peer reached this server, not what a proxy in front of it claims in
// X-Forwarded-Proto.
export function peerProtocol(headers: Pick<Headers, "get">): { scheme: "http" | "https"; version?: string } {
  const recorded = (globalThis as Tracked)[TRACKING] ? headers.get(PROTOCOL_HEADER) : null;
  const [scheme, version] = (recorded ?? "").split("/");

  return { scheme: scheme === "https" ? "https" : "http", version: version || undefined };
}

// The client address: the peer, unless the peer is a trusted proxy. Then the
// nearest X-Forwarded-For hop that is not a trusted proxy wins, so clients
// behind the proxies cannot choose their own address.
export function clientAddress(headers: Pick<Headers, "get">, trustedProxies: string[]): string | undefined {
  const peer = peerAddress(headers);
  const trusted = networks(trustedProxies);
  const isTrusted = (address: string) => trusted.check(address, isIP(address) === 6 ? "ipv6" : "ipv4");

  if (!peer || !isTrusted(peer)) {
    return peer;
  }

  let client: string | undefined;

  for (const hop of (headers.get("x-forwarded-for") ?? "").split(",").reverse()) {
    const address = canonical(hop.trim());

    if (!address) {
      return peer;
    }

    client = address;

    if (!isTrusted(address)) {
      break;
    }
  }

  return client ?? peer;
}

const cache = new Map<string, BlockList>();

function networks(trustedProxies: string[]): BlockList {
  const key = trustedProxies.join(",");
  const cached = cache.get(key);

  if (cached) {
    return cached;
  }

  const list = new BlockList();

  for (const entry of trustedProxies) {
    const [address = "", prefix] = entry.split("/");
    const type = isIP(address) === 6 ? "ipv6" : "ipv4";

    if (prefix === undefined) {
      list.addAddress(address, type);
    } else {
      list.addSubnet(address, Number(prefix), type);
    }
  }

  cache.set(key, list);

  return list;
}

// Plain IPv4 for IPv4-mapped IPv6 addresses; undefined for anything that is
// not an IP address.
function canonical(value: string | undefined): string | undefined {
  if (!value) {
    return undefined;
  }

  const address = value.startsWith("::ffff:") && isIP(value.slice(7)) === 4 ? value.slice(7) : value;

  return isIP(address) ? address : undefined;
}
