[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/volume-step/)
# Volume Step

Minimal Windows volume-control app built in Rust with configurable volume-key step sizes (`1..=10`).

![Volume Step preview](assets/preview.gif)

## Security & Scan

![VirusTotal scan for volume_step-v0.1.0-x64.exe](assets/virustotal.png)

## Download
Grab `volume_step-v0.1.0-x64.exe` from the [Releases](https://github.com/boyanpp-sudo/volume_step/releases) page and run it directly—no installer required.

## Usage
- Open the app from the tray icon to set your step size and click **Save**.
- Toggle **Start with Windows** if you want it to launch automatically (managed via `HKCU`).
- Settings are stored in `%APPDATA%\VolumeStep\settings.txt`.

## Build from Source
```powershell
cargo build --release
```

The compiled binary will be at `target\release\volume_step.exe`.

*Licensed under MIT.*
