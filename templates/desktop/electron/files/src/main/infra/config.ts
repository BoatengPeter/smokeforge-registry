import { app } from "electron";

import { resolveApiUrl } from "./api-url";

/** DESKTOP_API_URL when the app was built; see electron.vite.config.ts. */
declare const __DESKTOP_API_URL__: string;

export type AppConfig = {
  apiBaseUrl: string;
  syncEnabled: boolean;
  isDevelopment: boolean;
};

export function loadConfig(): AppConfig {
  return {
    apiBaseUrl: resolveApiUrl(process.env.DESKTOP_API_URL, __DESKTOP_API_URL__, app.isPackaged),
    syncEnabled: process.env.DESKTOP_SYNC_ENABLED === "true",
    isDevelopment: !app.isPackaged,
  };
}
