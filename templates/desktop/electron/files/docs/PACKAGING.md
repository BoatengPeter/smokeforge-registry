# Packaging

```bash
make package-dir
make package
```

An installed app has no `.env`, so the address of your API is built in. Both commands
stop when `DESKTOP_API_URL` is missing or points at this computer:

```bash
DESKTOP_API_URL=https://api.example.com make package
```

Use `DESKTOP_API_URL=none` when the app uses no API. An app that was packaged another way
without an address shows an error and closes.

electron-builder produces:

- macOS: `dmg` and `zip`
- Windows: `nsis`
- Linux: `AppImage` and `deb`

The packaged app is built from `out/` and uses the custom `app://bundle` origin.
The `afterPack` hook applies Electron fuses. It requires `@electron/fuses` at
build time.

The Smoke app icon ships in `resources/icon.png`, `resources/icon.ico`, and
`resources/icon.icns`. electron-builder uses the platform icon for the app
bundle and installers; the main process loads the PNG for the runtime window
icon.

## Build pipeline

```mermaid
flowchart LR
    Source[TypeScript sources] --> Vite[electron-vite build]
    Vite --> Out[out/main, out/preload, out/renderer]
    Out --> Builder[electron-builder]
    Builder --> Fuses[afterPack fuses]
    Fuses --> Artifacts[dmg / zip / nsis / AppImage / deb]
```

## Signing

- macOS: Developer ID certificate + notarization credentials in CI secrets
- Windows: Authenticode/EV certificate in CI secrets
- Linux: package signing policy is project-specific

Do not commit signing certificates. The default config intentionally contains
no credentials.

## Linux desktop integration

`electron-builder.yml` sets `linux.desktop.entry.StartupWMClass` to the bundle
id, and `package.json` `desktopName` makes the running window report the same
`app_id`, so the installed launcher's icon appears in the dock. Keep the two in
sync if you change the bundle id.
