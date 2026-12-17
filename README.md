# Scribe

Scribe types out text one key at a time, the way a person would, from a small overlay that stays on top of everything else. Copy some text, hit Paste, click where you want it typed, press F8.

## The HUD

It floats above your other windows and, by default, clicking it doesn't take focus away from the app you're typing into. Drag any empty part of it to move it. Right-click for the quick menu.

It's a glass panel in white and blue, or dark if you prefer (Settings > Theme, or the ☀/🌙 button; "Match Windows" follows your Windows app mode). On Windows, Scribe frosts whatever is behind it: it grabs that part of the screen a dozen times a second, blurs it, and draws it inside the HUD's outline, with a glossy rim and a soft highlight on top. Windows' own blur can't follow a rounded shape, which is why Scribe does it itself. While frosting is on, Windows leaves the HUD out of screenshots and screen recordings.

- **Shapes:** rectangle, rounded (with an adjustable corner radius), pill (a slim one-line bar) and circle (a play button with a progress ring; scroll over it to change speed). The window itself is cut to the shape, so the corners really are gone and clicks there go to whatever is behind.
- **Size:** drag the corner grip, or set exact width and height in Settings.
- **Opacity:** 15% (barely-there glass) to 100% (frosted white). With "Go solid when the mouse is over it" ticked, it turns fully visible while you hover over it. You can also switch the frosting off.
- **Text size:** 70% to 180%.

Your text, settings, hotkeys and the HUD's position are saved when you close it.

## Speed

Anywhere from 5 to 600 words per minute, and you can change it mid-sentence: drag the slider, tap − / +, scroll over the circle, or use Ctrl+Shift+Up / Down from any app.

**Human feel** (0 to 100%) makes the gaps between keys uneven, the way real typing is. Scribe also pauses a little after commas and a bit longer after full stops and new lines (you can set this in Settings).

## Lock to a window (type in the background)

Click into the document you want typed, then press **Ctrl+Shift+L** (or the 🔓 button). Scribe now sends every character straight to that window, so you can switch to a movie, a game or anything else and the typing carries on behind it. Press it again to unlock.

When nothing is locked, Scribe types into whichever window has focus. While unlocked it also holds off if you're holding Ctrl, Alt or Win, or if the HUD itself has focus, so it never fires shortcuts or types into itself.

Lock mode posts characters to the window directly, without going through the keyboard. Notepad, Word, WordPad and most normal desktop apps accept this. Some browsers and Electron apps ignore it, so give it a quick test with a short paragraph first. If a window ignores it, use unlocked mode.

## Hotkeys

These work from any app. To change one, open Settings, click its key, then press the new combination (Esc cancels, ↺ puts the default back). Scribe warns you if two actions share a combination or if another app already has it. A single letter or number needs Ctrl or Alt with it, so it can't take over normal typing; F-keys can be used on their own.

| Default | Does |
| --- | --- |
| F8 | Start, pause, resume |
| F9 | Stop |
| Ctrl+Shift+Up / Down | 5 wpm faster / slower |
| Ctrl+Shift+L | Lock / unlock to the window in front |
| Ctrl+Shift+H | Hide / show the HUD |

## Command line

```
scribe --clipboard                 type whatever you last copied
scribe --file notes.txt --wpm 90   type a file at 90 wpm
type notes.txt | scribe --stdin    pipe text in
scribe --file essay.txt --window "Document1 - Word"
                                   type into that window in the background
```

`--window` locks onto the first open window whose title contains that text.

Other options: `--jitter 0-100`, `--countdown <seconds>` (default 3), `--punct-pause <ms>`.

## Getting scribe.exe

Every push to `main` builds a fresh `scribe.exe` on GitHub Actions. Open the latest run under the Actions tab and download the `scribe-windows` artifact. Tagging a commit `v1.0` (or any `v*`) also attaches the exe to a GitHub release.

## Building it yourself

You need Rust (https://rustup.rs).

```
cargo build --release
```

The program ends up at `target/release/scribe.exe`, with the quill icon built in.

Cross-compiling from Linux:

```
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64
cargo build --release --target x86_64-pc-windows-gnu
```

## Testing lock mode

`scripts/lock-test.ps1` opens a small text box, sends it to the background (add `-Minimize` to minimize it), has Scribe type a paragraph into it with `--window`, and checks that every character arrived.

## Good to know

- Windows can't let a normal app type into a program running as administrator. To type into one of those, run Scribe as administrator too.
- Some websites and exam tools detect or block automated input. Using Scribe there is your call.
- On a dark taskbar the icon is a black quill on a transparent background, so it can be hard to see.
