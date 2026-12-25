import { app, dialog } from "electron";

import { bootstrap } from "./bootstrap";

void bootstrap().catch((error: unknown) => {
  console.error("desktop bootstrap failed", error);
  // Nobody sees the console of an installed app.
  if (app.isPackaged) {
    dialog.showErrorBox(`${app.name} could not start`, error instanceof Error ? error.message : String(error));
  }
  app.quit();
});
