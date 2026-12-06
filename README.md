<p align="center">
  <img src="assets/winos.ico" alt="WinOS" width="112">
</p>

<h1 align="center">WinOS</h1>

<p align="center">
  <b>A lightweight, Liquid Glass desktop shell for Windows 11 — native, written in Rust.</b><br>
  Dock · Menu Bar · Dock Tray · Tray &amp; Volume Popups · Visor · Quick Panel · Quick Search · Scene · Widgets (~15 MB idle RAM)
</p>

<p align="center">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-0078D4?logo=windows11&logoColor=white">
  <img alt="Rust" src="https://img.shields.io/badge/Made%20with-Rust-orange?logo=rust">
  <img alt="License" src="https://img.shields.io/badge/License-PolyForm%20Noncommercial%201.0.0-blue">
  <img alt="Telemetry" src="https://img.shields.io/badge/telemetry-none-success">
  <a href="https://github.com/kieenn/winos/releases"><img alt="Releases" src="https://img.shields.io/github/v/release/kieenn/winos?include_prereleases&label=releases"></a>
</p>

<p align="center">
  <a href="#-whats-new--upgraded-in-winos">WinOS Upgrades</a> ·
  <a href="#-core-features">Features</a> ·
  <a href="#-modular-architecture">Modular</a> ·
  <a href="#-keyboard-shortcuts">Shortcuts</a> ·
  <a href="#-install--uninstall">Install</a> ·
  <a href="#-build-from-source">Build</a> ·
  <a href="#-privacy">Privacy</a> ·
  <a href="#-license--acknowledgements">License</a>
</p>

> [!IMPORTANT]
> **Disclaimer.** WinOS is an independent desktop shell project and is **not affiliated with, endorsed by, or sponsored by Microsoft Corp. or Apple Inc.** in any way. All product names, logos, and trademarks belong to their respective owners. WinOS ships no proprietary OS assets.

<p align="center">
  <img src="assets/screenshots/desktop.png" alt="WinOS Desktop" width="900">
</p>

---

## ✨ What is WinOS?

**WinOS** is a native desktop shell for **Windows 11** written completely in **Rust** and powered by **Windows.UI.Composition** for GPU-composited Liquid Glass materials and spring animations.

- **Zero web bloat**: no Electron, no WebView, no .NET runtime, no background telemetry services (~15 MB private memory at idle).
- **Drop-in Windows shell replacement**: combines a GPU-magnified Dock, an adaptive top Menu Bar, a floating Liquid Glass Dock Tray, custom System Tray & Volume popups, Quick Search, Control Center (Quick Panel), Scene window management, and Desktop Widgets.
- **Built on ABRA**: WinOS builds upon the [ABRA](https://github.com/abdeealfarizi/abra) codebase and heavily upgrades its Liquid Glass rendering, Windows 11 system tray & audio integration, multi-monitor defaults, multi-profile browser support, fullscreen Game Mode, and standalone native Rust installer.

---

## 🌟 What's New & Upgraded in WinOS

- **Liquid Glass & Edge Refraction Engine**:
  - 4-layer `Windows.UI.Composition` pipeline combining D2D1 backdrop Gaussian blur + saturation, adaptive color tint, specular highlight gradient, and rounded stroke rim.
  - **Liquid Glass ("Liquify")** mode adds a crisp 1.0px vertical specular rim with a subtle **chromatic aberration edge fringe** (warm red-to-blue refraction along the rim), plus automatic 3-tier degradation (`Full` / `Light` / `Solid`) for Game Mode, battery saver, or remote sessions.
  - **8 Theme Presets**: **Default**, **Tahoe** (Liquid Glass with chromatic edge refraction), **Aqua**, **Prism**, **Neon**, **Aurora**, **Stealth**, and **Pixel**.
- **Floating Bottom Dock Tray Pill**:
  - Matches the Dock's height, corner radius, and Liquid Glass material across all connected monitors (`Screen::All`).
  - **Flexible placement**: place status icons & system tray at the **Bottom** (floating pill beside the Dock), in the **Menu Bar**, or **Both** (*Settings → General / Dock / Menu Bar*).
  - **Dual click actions**:
    - **Tray chevron**: left-click opens the Liquid Glass Tray Popup (or Windows native tray if *Windows Native* is enabled); right-click opens the opposite mode.
    - **Wi-Fi**: left-click opens the Wi-Fi picker; right-click opens the Bluetooth picker.
    - **Bluetooth**: left-click opens the Bluetooth picker; right-click toggles Bluetooth power directly and syncs across Menu Bar and Control Center.
    - **Volume / Control**: left-click opens the **Volume & Audio Output Switcher Popup**; right-click opens **Control Center** anchored above the pill.
    - **Battery & Clock**: live battery percentage (green when charging, orange at ≤20%) and a two-line clock/date (`DD/MM/YYYY`) that peeks Windows Notifications/Calendar on click.
- **Liquid Glass System Tray Popup & Smart App-Aware Context Menus**:
  - 4-column Liquid Glass icon grid discovering running background/tray apps (including `.exe` paths and UWP AUMIDs), with a setting to switch between **Liquid Glass** and **Windows Native** tray.
  - Right-clicking tray apps provides smart, app-aware shortcuts:
    - **NVIDIA / GPU apps**: direct **NVIDIA App / GeForce Experience** and **NVIDIA Control Panel** shortcuts.
    - **Windows Security**: *Security Dashboard*, *Quick Scan*, and *Protection Settings*.
    - **OneDrive**: *Open OneDrive Folder* and *Open OneDrive*.
    - **XAMPP**: *Open Control Panel*, *Open htdocs Folder*, and *Open Localhost*.
    - **Chromium browsers (Chrome / Edge / Brave)**: *New Window*, *New Incognito / InPrivate Window*, and *Show in Explorer*.
    - Plus *Windows Native Menu…*, *Exit*, and *Force Quit*.
- **Custom Volume & Audio Output Switcher Popup**:
  - Live `%` / muted badge, circular mute toggle, draggable accent slider, and up to 6 active audio output endpoints with automatic device-type icons (Headphones/Earbuds, HDMI/Monitor/GPU audio, Bluetooth, Speakers).
  - True **one-click default audio output switching** across all 3 Windows audio roles (Console, Multimedia, Communications) via COM `IPolicyConfig::SetDefaultEndpoint`, plus a *Sound Settings…* shortcut.
- **Multi-Profile Browser Support in the Dock**:
  - Automatically parses **Chrome, Edge, and Brave** `Local State` profiles and per-profile `.ico` icons.
  - Splits non-default browser profiles into separate Dock entries, lists up to 12 profiles in the Dock right-click menu, and lets you pin individual browser profiles (`?--profile-directory=...`).
- **Windows Key Interception & Windows 11 Brand Badge**:
  - Single-tap `Win` opens the **WinOS App Grid (Launchpad)** while seamlessly replaying `Win + <key>` combinations (`Win+E`, `Win+D`, etc.) and cleanly handling `Win+L` lock without stuck keys.
  - Built-in procedural 4-pane **Windows 11 logo badge** in the Menu Bar (with support for picking any custom logo image).
- **Auto Game Mode, Capture-Tool & External-Launcher Awareness**:
  - **Auto Game Mode** detects fullscreen games/apps (including D3D exclusive fullscreen) and pauses heavy blur and window animations, dropping glass to `Solid` tier to preserve frame rate.
  - Recognizes **12+ screenshot/capture tools** (Snipping Tool, ShareX, Flameshot, Snipaste, PixPin, Lightshot, Greenshot, PicPick, FastStone, Screenpresso, etc.) so capturing the screen never dismisses open WinOS popups or menus.
  - Politely yields topmost Z-order to **11+ external launchers** (PowerToys Run, Flow Launcher, Raycast, Everything, Listary, uTools, Wox, Keypirinha, etc.).
- **Multi-Monitor `Screen::All` & Resilient Shell Recovery**:
  - Dock, Dock Tray, and Menu Bar span all monitors (`Screen::All`) by default with per-monitor DPI scaling and live hotplug/display-change rebuilding.
  - Hides both primary (`Shell_TrayWnd`) and secondary (`Shell_SecondaryTrayWnd`) Windows taskbars with atomic crash-recovery markers and the `winos-guard.exe` watchdog (restores taskbars, parked windows, and replaced cursors).
  - Auto-recovers from GPU/D3D device loss and Explorer restarts (`TaskbarCreated`), and registers fast logon startup via **Windows Task Scheduler** (`WinOS Autostart`) with Registry fallback.
- **Self-Contained Native Rust Installer (`WinOS-Setup.exe`)**:
  - Single executable (`crates/setup`) bundling `winos.exe` and `winos-guard.exe`, installing per-user to `%LOCALAPPDATA%\Programs\WinOS` (no UAC/admin rights required), writing `uninstall.exe`, creating Desktop & Start Menu shortcuts, registering in *Windows Settings → Apps*, and supporting `--uninstall` / `--quiet` full cleanup.

---

## 🧩 Modular Architecture

Every component in WinOS is independent — keep only what fits your workflow:

| Component | Where to configure / toggle |
|---|---|
| **Dock** | *Settings → Dock → Enable Dock* |
| **Menu Bar** | *Settings → Menu Bar → Enable Menu Bar* |
| **Tray Position & Style** | *Settings → Dock / Menu Bar* (**Bottom · Menu Bar · Both**, **Liquid Glass · Windows Native**) |
| **Visor / Capsule** | *Settings → Visor → Enable Visor* (off by default) |
| **Desktop Widgets** | Right-click a widget → *Remove Widget*, or *Settings → Widgets* |
| **Scene (Stage Manager)** | *Settings → Scene*, or Control Center toggle |
| **Screen Corners** | *Settings → Screen Corners* (set each corner to *None* to disable) |
| **Windows Taskbar** | *Settings → General → Hide the Windows taskbar* |
| **Desktop Icons** | *Settings → General → Hide desktop icons while WinOS runs* |
| **Auto Game Mode** | *Settings → General → Auto Game Mode (pause heavy effects in fullscreen)* |
| **Windows Key (`Win`)** | *Settings → General → Open WinOS Apps when pressing Windows key* |

---

## 📖 Core Features

<details open>
<summary><b>🎛 Dock (Deck)</b></summary>

- **GPU-accelerated magnification**: spring-damped cosine magnification driven by `Windows.UI.Composition` expression animations across all monitors (`Screen::All`).
- **Live window previews**: hover a running app (marked with an active dot) for up to 6 live DWM window thumbnails with an animated close (`×`) button.
- **Pin, organize & drag-and-drop**: right-click → *Keep in Dock* / *Remove from Dock*, drag icons to reorder, drag upward to unpin, drop `.exe`/`.lnk` files onto the Dock to pin, or set custom icons via *Change Icon…*.
- **Multi-profile browsers, Downloads & Trash**: list and pin separate Chrome/Edge/Brave profiles, browse the 10 latest files in the **Downloads** stack, and use the dynamic full/empty glass **Trash** icon (*Empty Trash*).
- **Behavior & minimize effects**: choose **Fixed**, **Overlay**, or **Smart** auto-hide, squircle icon plates + 4 icon styles (*Default*, *Dark*, *Clear*, *Tinted*), and **Genie (Funnel)** or **Scale** minimize animations (*Settings → Dock*).

</details>

<details open>
<summary><b>📋 Menu Bar (Rail) & Dock Tray</b></summary>

- **4 background styles**: **Transparent** (subtle shade + text shadow), **Light**, **Dark**, and **Material** (full Liquid Glass backdrop blur).
- **Animated sliding capsule highlight**: morphing pill capsule behind active and hovered menu items with tactile press-bounce feedback.
- **Logo menu & app menus**: Windows 11 badge (or custom logo image) for system actions (About this PC, System Settings, Microsoft Store, WinOS Settings, App Grid, Overview, Force Quit, Sleep, Restart, Shut Down, Lock Screen), plus real Win32 menu scraping and curated menus for browsers, File Explorer, Office, and code editors.
- **Status & popups**: configurable tray placement (*Bottom* / *Menu Bar* / *Both*), live Wi-Fi signal strength & Bluetooth device pickers, battery percentage (*Inside*, *Outside*, or *Hidden*), Clock, Quick Search, Control Center, Liquid Glass Tray popup, and Volume / audio output switcher popup.

</details>

<details open>
<summary><b>🕳 Visor & Capsule</b> <i>(optional — enable in Settings → Visor)</i></summary>

A glass pill at the top center of the screen, configurable as an edge-attached **Visor** or floating **Capsule** with a dedicated nine-grid drop-shadow and liquid **droplet squash/stretch** morph animation:

<p align="center">
  <img src="assets/screenshots/visor-capsule.png" alt="WinOS Visor in Capsule shape" width="480">
</p>

- **Play tab & 3-band Audio Aurora**: media card with seekable scrubber, album-art **Aurora** waves reacting to live loopback bass/mids/treble, 4 visualizers (*Bars*, *Spectrum*, *Wave*, *Dots*), and live scrolling lyrics (local `.lrc` in `%APPDATA%\WinOS\lyrics` or [LRCLIB](https://lrclib.net)) with soft-blurred inactive lines.
- **Focus sessions & Tasks**: configurable Focus/Break timers (*Work*, *Study*, *Reading*, or custom) with a 7-day chart + 5-day Windows Calendar strip, plus inline tasks/reminders (`Ctrl + Alt + N`) supporting natural inputs like `15:30 meeting`, `10m stretch`, or `tomorrow 08:00 report` (with optional toggles to hide Focus/Task tabs).
- **Meeting companion & Downloads**: countdown and **Join** button for Meet/Zoom/Teams events from Windows Calendar, mic/camera privacy dots, and download progress rings for browsers, Steam, and Microsoft Store.
- **File Shelf, Quick Actions & Send to Phone**: drop files onto up to 5 zones (*Save to Shelf*, *Send to Phone* via local LAN HTTP + QR code, *Copy to…*, *Open with…*, and *Quick Actions* to shrink/convert images or zip files).

<p align="center">
  <img src="assets/screenshots/notch-play.png" alt="Visor Play tab with song card and lyrics" width="560">
</p>

</details>

<details>
<summary><b>🎚 Control Center (Quick Panel)</b></summary>

- **19 configurable modules**: Wi-Fi, Bluetooth, Hotspot, Share, Airplane, responsive Now Playing card, Stage Manager, Mirror, Focus, Dark Mode, Screenshot, Display Brightness (DDC/CI external monitor support + software dimmer fallback) & Sound sliders with translucent "raindrop" drag thumbs, Battery, Lock, Overview, Apps, Calculator, and Timer.
- **Privacy Indicator Chip**: floating pill showing apps actively using the microphone or camera, clickable to open Windows privacy settings.
- **Edit Controls & Gallery**: drag tiles to reorder with live FLIP slide animations, resize via the corner drag grip (or Small/Medium/Large menu), and add/remove modules from the searchable Control Gallery.

<p align="center">
  <img src="assets/screenshots/quick-panel.png" alt="Quick Panel" width="320">
  <img src="assets/screenshots/quick-panel-edit.png" alt="Quick Panel Edit Mode" width="520">
</p>

</details>

<details>
<summary><b>🔍 Quick Search</b></summary>

- Open with `Alt + Space` as a morphing Liquid Glass pill that expands smoothly across 6 modes: **Search**, **Apps** (`Ctrl + 1`), **Files** (`Ctrl + 2`), **Actions** (`Ctrl + 3`), **Clipboard** (`Ctrl + 4`), and **Tasks** (`Ctrl + Alt + N` fallback).
- Includes a built-in instant calculator, fuzzy app & async file search with thumbnails and type filters, customizable quick-key actions, clipboard stack (text, color swatches, image thumbnails, and pins), a clipboard-to-QR generator, and a screen color picker.

<p align="center">
  <img src="assets/screenshots/quick-search.png" alt="Quick Search" width="560">
</p>

</details>

<details>
<summary><b>🧱 Desktop Widgets</b></summary>

- Clock, World Clock, Calendar (Today / Month), Battery, and System Monitor (CPU & RAM) in **Original** or **Crystal** glass material, snapping to a desktop grid.

<p align="center">
  <img src="assets/screenshots/widgets-desktop.png" alt="Widgets in Original material" width="360">
  <img src="assets/screenshots/widgets-crystal.png" alt="Widgets in Crystal material" width="360">
</p>

</details>

<details>
<summary><b>🎬 Scene, Overview, App Grid, Screen Corners & Window Effects</b></summary>

- **Scene**: keeps background windows as live tilted cards in a side strip; click to bring forward or `Shift + Click` to group.
- **Overview (`Ctrl + ↑`)**: bird's-eye view of open windows and virtual desktops.
- **App Grid (`Win` or `Ctrl + Shift + Space`)**: full-screen launcher grid of installed applications.
- **Window FX & Screen Corners**: curved-mesh Genie (Funnel) & Scale minimize animations, soft active-window drop shadow, and 4 configurable Screen Corners.

<p align="center">
  <img src="assets/screenshots/apps.png" alt="WinOS App Grid" width="560">
</p>

</details>

<details>
<summary><b>🎨 Appearance, Presets, Themes & Settings</b></summary>

- **8 Presets**: *Default*, *Tahoe*, *Aqua*, *Prism*, *Neon*, *Aurora*, *Stealth*, and *Pixel*.
- **Materials & typography**: Auto / Light / Dark mode, custom accent colors, Blur / Crystal / Matte Black materials separately for Dock & Notch, adjustable blur, transparency, edge glass refraction, **Inter**, **Segoe UI**, **Bahnschrift**, or **Monospace** fonts, **Reduce motion**, icon packs (`%APPDATA%\WinOS\iconpack`), and `.abratheme` community theme import/export across a searchable 9-page Liquid Glass Settings window.

</details>

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Win` (single tap) | Toggle WinOS App Grid *(preserves all `Win + <key>` combos & `Win+L`)* |
| `Alt + Space` | Open Quick Search |
| `Ctrl + Shift + Space` | Open App Grid |
| `Ctrl + 1` … `4` | Inside Quick Search: Apps · Files · Actions · Clipboard |
| `Ctrl + Alt + N` | Add a task or reminder (in Visor or Quick Search Tasks) |
| `Ctrl + ↑` | Open Overview |
| `Alt + Tab` | WinOS window switcher *(when Scene switcher is enabled)* |
| ``Alt + ` `` / ``Alt + Shift + ` `` | Cycle windows of the active application |
| `Ctrl + Alt + H` | Minimize all windows of the active application |
| `Ctrl + Alt + M` | Minimize the active window |
| `Ctrl + Alt + Q` | Close/quit the active application |
| `Ctrl + A` / `Ctrl + Backspace` | Select all / clear input in Quick Search |
| `Esc` | Close the active overlay |

---

## 🚀 Install & Uninstall

> **System requirement:** **Windows 11** (build 22000 or newer), 64-bit (`x86_64`).

Download the latest release from **[GitHub Releases](https://github.com/kieenn/winos/releases)**:

### Option 1: Installer (`WinOS-Setup.exe`)
1. Run `WinOS-Setup.exe`.
2. If Windows SmartScreen warns about an unsigned executable, click **More info → Run anyway** (or build from source below).
3. Installs per-user to `%LOCALAPPDATA%\Programs\WinOS` with **no administrator rights** required, creates Desktop & Start Menu shortcuts, registers in *Windows Settings → Apps*, and launches WinOS immediately.

### Option 2: Portable
1. Extract the release archive to any permanent folder.
2. Keep `winos.exe`, `winos-guard.exe`, and any bundled assets together, then run `winos.exe`.

> **SmartScreen / Antivirus note:** Because `winos.exe` and `WinOS-Setup.exe` are currently unsigned and perform desktop shell tasks (taskbar management, window positioning, keyboard shortcuts), heuristic scanners may trigger false positives. All source code is publicly available in this repository so you can audit and compile every binary yourself.

### Quit & Uninstall
- **Quit**: right-click an empty area of the Dock (or the logo menu) → **Quit WinOS**. Both primary and secondary Windows taskbars and any parked windows are restored automatically. If `winos.exe` ever terminates unexpectedly, `winos-guard.exe` recovers taskbars, parked windows, and cursors.
- **Uninstall**: go to *Windows Settings → Apps → Installed apps → WinOS → Uninstall* (or run `%LOCALAPPDATA%\Programs\WinOS\uninstall.exe --uninstall`). Remove `%APPDATA%\WinOS` as well for a full reset.

---

## 🛠 Build from Source

### 1. Prerequisites
- **Rust** (MSVC toolchain):
  ```powershell
  rustup default stable-x86_64-pc-windows-msvc
  ```
- **Visual Studio Build Tools** with the **Desktop development with C++** workload and the **Windows 11 SDK**.
- **Git**.

### 2. Clone & Build
```powershell
git clone https://github.com/kieenn/winos.git
cd winos

# Build WinOS and the watchdog binary
cargo build --release -p nacre-app -p abra-guard

# Optional: build the self-extracting installer (requires winos.exe and winos-guard.exe in target\release\)
cargo build --release -p winos-setup
```

Outputs are written to `target\release\`:
- `winos.exe` — main desktop shell
- `winos-guard.exe` — taskbar & window recovery watchdog
- `WinOS-Setup.exe` — per-user installer/uninstaller (when `winos-setup` is built)

### 3. Tests & Safe Isolated Run
```powershell
# Run unit tests
cargo test --workspace

# Run an isolated test instance without modifying your real %APPDATA%\WinOS config or hiding the taskbar
$env:NACRE_CONFIG_DIR = "$PWD\target\cfg-test"
.\target\release\winos.exe --keep-taskbar --exit-after 30
```

Supported CLI flags: `--keep-taskbar`, `--hide-taskbar`, `--no-dock`, `--no-island`, `--no-hud`, `--appbar`, `--dock-mode <mode>`, `--island-mode <mode>`, `--glass <full|light|solid>`, `--open-settings`, `--open-widgets`, `--exit-after <seconds>`, `--add-app <path>`, `--set-icon <app|start|launchpad> <image>`.

### Project Layout

| Path | Description |
|---|---|
| `crates/core` | Pure, unit-tested core logic: settings, 8 theme presets, squircle icon plating, Windows 11 badge & SDF symbols, i18n, Dock/Visor/Widget state, QR & LRC parsers |
| `crates/platform` | Win32 & WinRT integration: multi-monitor & browser-profile enumeration, COM audio output switching, media, Wi-Fi, Bluetooth, native taskbar & tray peeking, Task Scheduler autostart, capture-tool & launcher detection, LAN send server |
| `crates/ui` | Liquid Glass & chromatic refraction composition layer (`Windows.UI.Composition`) and live window capture |
| `crates/app` | Main `winos` binary: Dock, Menu Bar, Dock Tray, Tray & Volume Popups, Visor, Control Center, Quick Search, Scene, Widgets, Window FX, Win key handler, Settings |
| `crates/guard` | `winos-guard` watchdog process that restores primary/secondary taskbars, parked windows, and cursors on unexpected exit |
| `crates/setup` | `WinOS-Setup` native Rust self-extracting per-user installer & uninstaller |
| `assets/` · `docs/` · `installer/` · `tools/` | Application icons, Inter font, screenshots, guides, legacy Inno Setup scripts, and verification scripts |

---

## ⚙️ Configuration & Troubleshooting

- **Config directory**: `%APPDATA%\WinOS` (override with `NACRE_CONFIG_DIR`). On first launch, WinOS automatically migrates `settings.cfg` and `pins.txt` from legacy `%APPDATA%\ABRA` or `%APPDATA%\Nacre` directories if present.
- **Files**: `settings.cfg`, `pins.txt`, `icons.txt`, `cc_layout.txt`, `widgets.txt`, `actions.txt`, `todo.txt`, `lyrics\`, `winos.log`, and `winos-guard.log`.
- **Taskbar missing after an unexpected crash**: launch `winos.exe` and quit normally, or run `winos-guard.exe`.
- **A window seems missing**: Scene may have parked it; relaunching or quitting WinOS cleanly restores parked windows.
- **Phone cannot open the Send to Phone link**: ensure both devices are on the same Wi-Fi network and allow `winos.exe` on **Private networks** in Windows Firewall.
- **Wi-Fi menu only shows saved networks**: Windows requires **Location** permission for apps to scan nearby SSIDs.
- **A global shortcut does not respond**: another application already registered that hotkey (check `%APPDATA%\WinOS\winos.log`).

---

## 🔒 Privacy

**WinOS collects zero telemetry, analytics, or crash reports.** Everything stays locally on your PC inside `%APPDATA%\WinOS`.

- **Lyrics lookup (optional)**: when no local `.lrc` file exists, WinOS queries [LRCLIB](https://lrclib.net) using only track metadata (title, artist, album, duration). Can be disabled in *Settings → Visor*.
- **Send to Phone**: starts a temporary local-only HTTP server on your LAN for the files you explicitly drop, stopping on Cancel, after 15 minutes of inactivity, or on exit.
- **On-demand local status**: reads Wi-Fi, Bluetooth, calendar, audio endpoints, background tray apps, and download progress locally without uploading anything.
- **Keyboard hooks**: used strictly locally for `Win` key App Grid activation, Smart Menu Bar auto-hide, and `Alt+Tab` switcher integration; keystrokes are never logged or transmitted.

---

## 📄 License & Acknowledgements

WinOS is distributed under the **[PolyForm Noncommercial License 1.0.0](LICENSE.md)** — you may use, study, modify, and share it for **noncommercial** purposes; commercial use requires written permission from the copyright holder.

WinOS is derived from and extends **[ABRA](https://github.com/abdeealfarizi/abra)** by Abdee Alfarizi.  
The bundled **Inter** font is © The Inter Project Authors under the SIL Open Font License 1.1 ([`assets/fonts/Inter-LICENSE.txt`](assets/fonts/Inter-LICENSE.txt)).

Required Notice: Copyright (c) 2026 Abdee Alfarizi
