/**
 * Headers that tell the API which visitor a server-side call is for. Without
 * them every visitor shares the web server's address and one rate limit. The
 * API honours them only when TRUSTED_PROXIES lists this server.
 */
export function forwardedHeaders(incoming: Pick<Headers, "get">): Record<string, string> {
  const address = incoming.get("x-forwarded-for")?.trim();

  return address ? { "X-Forwarded-For": address } : {};
}
