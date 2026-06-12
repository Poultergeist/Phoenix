<p align="center">
  <img src=".github/banner.png" alt="Phoenix" width="100%">
</p>

# Phoenix

Carry your installed apps across a clean Windows reinstall. Phoenix scans what's
installed, saves a portable plan, and reinstalls everything on a fresh system —
the same machine reborn from the ashes.

> ⚠️ Early work in progress · Windows only.

## What it does

- **Scan** installed programs from the registry, **winget**, **Chocolatey**, and
  **Steam**, merged into one deduplicated list with portable IDs.
- **Save a `.phx` plan** — a portable container with **blake3 integrity**, optional
  **AES-256-GCM password encryption**, and optional **ed25519 signing**.
- **Reinstall** the selected apps via winget / choco / `steam://`, with live
  progress, a dry-run mode, and skip/cancel controls.
- **Drag-and-drop** a `.phx` onto the window; optional `.phx` file association.

## Download

Grab the latest build from [Releases](https://github.com/Poultergeist/Phoenix/releases):

- **`phoenix.exe`** — portable, no install required (needs WebView2, preinstalled on Win10/11)
- **`*-setup.exe`** / **`*.msi`** — classic installers

> Windows SmartScreen may warn on the unsigned build — click **More info → Run anyway**.
> (Code signing is on the roadmap.)

## Build from source

Requires Rust, Node + pnpm, and the MSVC C++ build tools.

```sh
pnpm install
pnpm tauri dev      # run in dev
pnpm tauri build    # build installers + portable exe
```

## Stack

Tauri 2 · React + TypeScript · Rust
