# KeySlant

**A tiny keyboard and mouse overlay for streaming.** It shows the keys you press as slanted
keycaps on a green background. Add it to OBS with a Chroma Key filter and your viewers see
your movement and clicks live.

![KeySlant overlay with Shift and Ctrl held](docs/overlay.png)

- **One small .exe.** No installer, no account, no internet.
- **Light on your PC.** Under 1% of one CPU core, and no GPU, so your game keeps its frames.
- **Easy to set up.** Click the keys you want in the Settings window, then press Save.
- **Private by design.** It reads only the keys you choose. Nothing is ever logged, stored
  or sent. See [Privacy and safety](#privacy-and-safety).

---

## Download

1. Open the [**Releases page**](../../releases/latest) and download
   `KeySlant-vX.Y.Z-windows-x64.zip`.
2. Right-click the zip and choose **Extract All…**. Extract it to a folder you own, such as
   `Documents\KeySlant`. Don't use `Program Files`, because KeySlant saves its settings
   next to the exe.
3. Double-click **`keyslant.exe`**.

> **"Windows protected your PC"?** The app isn't code-signed (signing certificates cost
> money), so SmartScreen warns about new downloads. Click **More info → Run anyway**. If you
> prefer, you can [build it yourself from source](#build-from-source) instead.

Windows 10 or 11, 64-bit. There is nothing to install and nothing to uninstall: delete
the folder to remove it.

---

## Quick start (2 minutes)

The first time you open KeySlant, two windows appear: the **overlay** (green) and
**KeySlant Settings**.

![Settings window, Keys tab](docs/settings-keys.png)

1. **Pick your keys.** In the **Keys** tab, click any key on the keyboard picture.
   Teal keys are shown on the overlay; click again to hide one. The mouse buttons (LMB,
   RMB, MMB, M4, M5) are on the right.
2. **Arrange them.** While Settings is open, drag keys around in the overlay window. Click a
   key to change its label, position or size.
3. **Style it.** The **Style** tab sets colors, slant, outline, corner radius, fade and font.
4. Click **Save**. Done. Next time KeySlant starts with your layout.

![Settings window, Style tab](docs/settings-style.png)

Changes preview live. Use **Revert** to undo back to the last save and **Defaults** to start
over.

### Opening Settings later

Use the **Settings** item in the overlay window's menu bar. You can also right-click the
title bar and choose **KeySlant Settings…**.

| In the overlay window | What it does |
|---|---|
| **Settings** (menu bar) | Opens the Settings window |
| **Always on top** (menu bar) | Keeps the overlay above other windows |
| **Hide menu (M)** (menu bar) | Hides the menu bar for a clean capture |
| **M** key | Shows or hides the menu bar (only when the overlay window is focused) |

**M** is KeySlant's only shortcut. It works only when you click on the overlay window
itself, so it never fires while you type or play.

---

## Add it to OBS

1. Leave KeySlant running. It can sit behind other windows, but **don't minimize it**.
2. In OBS: **Sources → + → Window Capture**.
   - **Window:** `[keyslant.exe]: KeySlant`
   - **Capture Method:** *Windows 10 (1903 and up)*
   - Untick **Capture Cursor**. Keep **Client Area** ticked so the menu bar isn't captured.
3. Right-click the source → **Filters → + → Chroma Key**.
   - **Key Color Type:** Green
   - Start with Similarity ≈ 400, Smoothness ≈ 80 and Key Color Spill Reduction ≈ 100,
     then adjust to taste.
4. Crop (Alt + drag the edges) and place it anywhere in your scene.

**Tip:** for sharp text, make the KeySlant window *bigger* and scale it *down* in OBS, not
the other way round. Set the size in **Settings → Window & Mouse**, or just drag the window
edges.

---

## Settings reference

Everything in the Settings window is saved to `config.toml` next to `keyslant.exe`. The file
is created the first time you click Save. It is plain text with a comment on every option, so you can also edit it in Notepad. KeySlant
reloads it automatically within a second of saving. If the file has a mistake, the overlay
shows the error and the line number instead of crashing.

| Tab | Options |
|---|---|
| **Keys** | Which keys and mouse buttons are shown; each key's label, position and size |
| **Style** | Outline / pressed / label colors, slant angle, outline thickness, corner radius, release fade, font size / weight / width, "show keys only while pressed", anti-aliasing |
| **Window & Mouse** | Always on top, menu bar, background color, window size, padding, frame-rate cap, polling rate, mouse graphic on/off, scroll-wheel mode |

**Supported keys:** A–Z, 0–9, F1–F24, Shift/Ctrl/Alt (plus left/right versions), Space, Tab,
Caps Lock, Esc, Enter, Backspace, the arrow keys, Insert/Delete/Home/End/PageUp/PageDown,
the punctuation keys, Win, and the mouse buttons Mouse1–Mouse5. You can show up to 64 at once.

### Mouse wheel

Windows doesn't let apps *poll* the wheel the way they poll keys, so there are three modes:

- **Focused** (default) shows scrolling only when KeySlant itself is under the cursor or
  focused. It is fully passive, but **it won't show scrolling while you're in a game.**
- **Raw input** (opt-in) also shows scrolling in-game. It uses the standard Windows Raw Input
  API for the **mouse only** (not a hook) and reads just the wheel direction. It costs a
  little extra CPU while the mouse moves, which is why it's off by default.
- **Off** hides the scroll arrows.

### Command-line options (optional)

```
keyslant.exe --settings          open the Settings window at start
keyslant.exe --config D:\my.toml use a different config file (handy for several layouts)
keyslant.exe --print-keys        print the held keys to the console (troubleshooting)
```

---

## Troubleshooting

**Keys don't light up while my game is focused.**
Run KeySlant **as administrator** if the game or its launcher runs as administrator,
because Windows stops normal apps from reading keys while an elevated window is focused.
Also check that the key is teal (shown) in Settings.

**OBS can't find the window / the capture is black.**
KeySlant must be running and **not minimized**. Choose the *Windows 10 (1903 and up)* capture
method.

**Green fringes around the keys.**
Raise Similarity/Smoothness a little and set Spill Reduction ≈ 100. For perfectly hard edges,
turn off **Smooth edges** in the Style tab. You can also use a black background with OBS's
*Luma Key* filter.

**"Could not save …"**
KeySlant is in a folder Windows won't let it write to (like `Program Files`). Move the folder
to `Documents` or your Desktop.

**Text looks blurry.**
Don't upscale the capture in OBS. Make the KeySlant window larger instead.

**I messed up my layout.**
Click **Defaults** in Settings, or delete `config.toml`. KeySlant falls back to its built-in
default layout.

---

## FAQ

**Is it safe to use with anti-cheat games?**
KeySlant was built to be as passive as possible:

- It does not hook the keyboard or mouse (no `SetWindowsHookEx`).
- It never opens, reads from or injects into any other process, including the game.
- It reads key state only through the normal Windows `GetAsyncKeyState` call, and only for
  the keys you enabled.

Those are the same kinds of calls countless ordinary apps make. **However, no third-party
tool can promise what an anti-cheat will or won't flag, and anti-cheat rules change.** Use it
at your own risk. If you're cautious, check your game's policy first.

**Does it record or send my keystrokes?**
No. It has no network code at all, no logging and no history. The only state it keeps is
"which of my enabled keys are held down right now". The only file it ever writes is
`config.toml`, and only when you click Save.

**Why does it use a green background instead of a transparent window?**
OBS Window Capture handles a solid color plus Chroma Key very reliably, at almost zero cost.
Transparent windows add GPU work and are often captured incorrectly.

**Can I have several layouts?**
Yes. Copy `config.toml` to e.g. `fps.toml`, then make a shortcut to
`keyslant.exe --config fps.toml`.

**Mac / Linux?**
Not currently. KeySlant is Windows-only.

---

## Privacy and safety

You can verify every claim below in the source code.

| Claim | How it's enforced |
|---|---|
| Reads only the keys you picked | `config::whitelist()` builds the list from enabled keys (plus mouse buttons if the mouse graphic is on). The input thread in `src/input.rs` polls only those, keeping a single 64-bit "held right now" value. There is no history or buffer. |
| No hooks | No `SetWindowsHookEx` anywhere. winit's own raw-input registration is turned off. |
| No other processes | No `OpenProcess`, `ReadProcessMemory`, `WriteProcessMemory`, `SendInput` or DLL injection. |
| No networking | No networking crates in `cargo tree`, and no networking DLLs (`ws2_32`, `winhttp`, `wininet`…) imported by the exe. |
| One file write | `std::fs::write` in `save_config()` (`src/main.rs`), triggered only by the Save button, writing only `config.toml`. |
| No GPU | Drawing is done on the CPU with tiny-skia and shown with plain GDI via softbuffer. |

Check it yourself:

```
grep -rnE "SetWindowsHook|TcpStream|UdpSocket|std::net|File::create|fs::write|OpenOptions" src/
cargo tree -e normal
```

---

## Build from source

1. Install Rust from <https://rustup.rs>. The default MSVC toolchain works, and so does
   `stable-x86_64-pc-windows-gnu`.
2. Build:

   ```
   git clone <this repo>
   cd keyslant
   cargo build --release
   ```

   The exe is `target\release\keyslant.exe`.
3. Run the tests with `cargo test`.
4. To make a release zip like the one on the Releases page, run
   `powershell -ExecutionPolicy Bypass -File scripts\package.ps1`. The zip appears in `dist\`.

**Releases are automatic.** Pushing a tag like `v1.0.1` runs
`.github/workflows/release.yml`, which tests, builds, zips and publishes a GitHub Release.

Dependency versions are pinned exactly. `windows-sys 0.59` and `softbuffer 0.4.6` are chosen
so that the GNU toolchain builds without extra tools.

### Project layout

```
config.toml       default layout (also embedded in the exe as the built-in default)
assets/           Saira Italic font + its license (OFL)
docs/             screenshots
scripts/          package.ps1: builds the release zip
src/main.rs       app, event loop, fades, hot reload, Save, command line
src/ui.rs         Settings window (drawn with tiny-skia)
src/menu.rs       native menu bar on the overlay window
src/input.rs      key polling thread (whitelist only) + optional raw-input wheel
src/config.rs     config format, validation, TOML writer for Save
src/layout.rs     key positions -> shapes
src/render.rs     drawing, text, error screen, app icon
```

---

## License

KeySlant is released under the [MIT License](LICENSE). It bundles the
[Saira](https://github.com/Omnibus-Type/Saira) font by Omnibus-Type under the SIL Open Font
License 1.1 ([assets/OFL.txt](assets/OFL.txt)). All artwork is drawn in code; no game
assets are used.

Not affiliated with or endorsed by any game developer or by OBS Project.
