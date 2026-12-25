import type { NextConfig } from "next";
import { env } from "./src/lib/env";
// smokeforge:anchor next-config-imports

// Importing env stops the build and the development server on an invalid value.
// Next.js copies a NEXT_PUBLIC_* value into the build only when it is set. Setting
// the defaults here keeps a value that appears later, in a container for example,
// from reaching the server but not the browser.
process.env.NEXT_PUBLIC_APP_LOCALE = env.NEXT_PUBLIC_APP_LOCALE;
process.env.NEXT_PUBLIC_APP_TIME_ZONE = env.NEXT_PUBLIC_APP_TIME_ZONE;

const securityHeaders = [
  { key: "X-Content-Type-Options", value: "nosniff" },
  { key: "Referrer-Policy", value: "strict-origin-when-cross-origin" },
  { key: "X-Frame-Options", value: "DENY" },
  {
    key: "Permissions-Policy",
    value: "camera=(), microphone=(), geolocation=()",
  },
];

const nextConfig: NextConfig = {
  output: "standalone",
  poweredByHeader: false,
  cacheComponents: true,
  partialPrefetching: true,
  // smokeforge:anchor next-config
  turbopack: {
    // smokeforge:anchor turbopack-config
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
  async headers() {
    return [
      {
        source: "/(.*)",
        headers: securityHeaders,
      },
    ];
  },
};

export default nextConfig;
