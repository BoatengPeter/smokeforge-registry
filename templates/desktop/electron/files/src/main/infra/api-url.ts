// The address of the API. electron.vite.config.ts builds DESKTOP_API_URL into the app,
// because an installed app has no .env, and `package` stops when it is not usable.

const developmentUrl = "http://localhost:8080";
// Never resolves (RFC 2606), so a request fails as it does offline.
const noApiUrl = "https://api.invalid";

/** Returns the address for an app you ship, or throws when it would not work there. */
export function releaseApiUrl(value: string | undefined): string {
  const url = value?.trim() ?? "";
  if (url === "none") return noApiUrl;

  if (!isRemote(url)) {
    throw new Error(
      `Invalid environment: DESKTOP_API_URL is "${url}". A packaged app needs the public address of ` +
        `your API, such as https://api.example.com, or "none" when it uses no API.`,
    );
  }

  return url;
}

/** The environment of the running app wins over the address it was built with. */
export function resolveApiUrl(runtime: string | undefined, built: string | undefined, packaged: boolean): string {
  const url = runtime?.trim();
  if (url) return url;

  return packaged ? releaseApiUrl(built) : built?.trim() || developmentUrl;
}

function isRemote(value: string): boolean {
  if (!URL.canParse(value)) return false;

  const { protocol, hostname } = new URL(value);
  const local = /^(localhost|.+\.localhost|127\..+|0\.0\.0\.0|\[::1?\])$/;

  return (protocol === "https:" || protocol === "http:") && !local.test(hostname);
}
