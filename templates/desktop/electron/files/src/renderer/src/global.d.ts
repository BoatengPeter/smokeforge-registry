import type { DesktopApi } from "@shared/types/desktop-api";

declare global {
  interface Window {
    desktopApi: DesktopApi;
  }

  interface ImportMetaEnv {
    readonly VITE_APP_LOCALE?: string;
    readonly VITE_APP_TIME_ZONE?: string;
  }
}

export {};
