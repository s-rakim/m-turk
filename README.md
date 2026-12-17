# Scribe

Scribe types out text one key at a time, the way a person would, from a small overlay that stays on top of everything else. Copy some text, hit Paste, click where you want it typed, press F8.

## The HUD

It floats above your other windows and, by default, clicking it doesn't take focus away from the app you're typing into. Drag it by anything that isn't a button (the title, the text, the gaps) to move it. Right-click for the quick menu.

It's a frosted glass panel, light or dark (Settings > Theme, or the ☀/🌙 button; "Match Windows" follows your Windows app mode). On Windows, Scribe frosts whatever is behind it: it grabs that part of the screen a dozen times a second, blurs it, and draws it inside the HUD's outline, with a glossy rim and a soft highlight on top. Windows' own blur can't follow a rounded shape, which is why Scribe does it itself. While frosting is on, Windows leaves the HUD out of screenshots and screen recordings.

- **Shapes:** rectangle, rounded (with an adjustable corner radius), pill (a slim one-line bar) and circle (a play button with a progress ring; scroll over it to change speed, ⚙ opens Settings and 🗖 takes you back to the full panel). The window itself is cut to the shape, so the corners really are gone and clicks there go to whatever is behind.
- **Glass colour:** Pearl (plain white frost), Sky, Lavender, Mint, Blush, Honey, or any colour from the picker.
- **Accent:** the two-colour gradient on the sliders, progress bar and Start button. Aurora (blue to violet) is the default; Lagoon, Sunset, Orchid, Meadow and Graphite are the others.
- **Size:** drag the corner grip, or set exact width and height in Settings.
- **Opacity:** 15% (barely-there glass) to 100% (frosted white). With "Go solid when the mouse is over it" ticked, it turns fully visible while you hover over it. You can also switch the frosting off.
- **Text size:** 70% to 180%.

Your text, settings, hotkeys and the HUD's position are saved when you close it.

## Several at once

Click **+** at the top of the HUD (or "Open another Scribe window" in the right-click menu, or just run `scribe.exe` again) for another Scribe. Each one has its own text, speed and lock, so you can have one typing an essay into Word while another fills in a Google Doc. They're called Scribe 1, Scribe 2 and so on; click a name (or use Settings > Name) to call it something you'll recognise. The name shows at the top of the HUD, on its window and in its tray tooltip.

The hotkeys stay with Scribe 1, since Windows only lets one program own a key combination. The others use their buttons. Each extra window keeps its settings in its own folder next to Scribe 1's, and starts out looking like Scribe 1.

## Speed

Anywhere from 5 to 600 words per minute, and you can change it mid-sentence: drag the slider, tap − / +, scroll over the circle, or use Ctrl+Shift+Up / Down from any app.

**Human feel** (0 to 100%) makes the gaps between keys uneven, the way real typing is. Scribe also pauses a little after commas and a bit longer after full stops and new lines (you can set this in Settings).

## Lock to a window (type in the background)

Click into the document you want typed, then press **Ctrl+Shift+L** (or the 🔓 button). Scribe now sends every character straight to that window, so you can switch to a movie, a game or anything else and the typing carries on behind it. Press it again to unlock.

As soon as locked typing starts, the HUD tucks itself away into the system tray, so it isn't floating over your movie. Click the blue quill in the corner of the taskbar to bring it back (hover over it to see how far along it is). Ctrl+Shift+H also shows and hides it. If you'd rather it stayed put, untick Settings > Typing > Background.

When nothing is locked, Scribe types into whichever window has focus. While unlocked it also holds off if you're holding Ctrl, Alt or Win, or if the HUD itself has focus, so it never fires shortcuts or types into itself.

Lock mode posts characters to the window directly, without going through the keyboard. Notepad, Word, WordPad and most normal desktop apps accept this. Some Electron apps ignore it, so give a new app a quick test with a short paragraph first. If a window ignores it, use unlocked mode.

### Browsers (Chrome, Edge, Brave, Vivaldi, Opera)

Chromium browsers throw away keystrokes sent to a window that isn't in front, so for them Scribe goes through a small helper extension instead. It sits in the `chrome-extension` folder next to `scribe.exe` (in this repo it's `extension/`). Load it once:

1. Open `chrome://extensions` (or `edge://extensions`).
2. Turn on **Developer mode** (top right in Chrome, left sidebar in Edge).
3. Click **Load unpacked** and pick the `chrome-extension` folder.

That's it. Settings > Typing > Browser in the HUD says "Helper extension connected" once Scribe and the browser have found each other (give it a few seconds after starting either one).

Then lock the same way as anywhere else: click into the Google Doc or text box, press Ctrl+Shift+L, and go do something else. Scribe locks onto the tab, not the window, so you can switch tabs, cover the browser or minimize it.

While it types, the browser shows a bar saying "Scribe helper started debugging this browser". That's how the extension gets to type: it uses the browser's DevTools input, the same thing automated tests use. The bar goes away when typing ends. Clicking Cancel on it stops the typing.

The helper only talks to Scribe on your own machine (127.0.0.1, ports 47321 to 47328, one per Scribe window), and Scribe only answers that one extension. Several Scribe windows can each lock onto a different tab at the same time. It can't type into the browser's own pages (settings, the web store, other extensions).

The extension's source is TypeScript in `extension/src`. `background.js` is checked in so you don't need Node to use it; after changing the source, run `npm install` and `npm run build` in `extension/`.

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

`--window` locks onto the first open window whose title contains that text. If that's a browser, Scribe waits up to 40 seconds for the helper extension to connect, then types into the tab showing in that window.

Other options: `--jitter 0-100`, `--countdown <seconds>` (default 3), `--punct-pause <ms>`.

## Getting scribe.exe

Every push to `main` builds a fresh `scribe.exe` on GitHub Actions. Open the latest run under the Actions tab and download the `scribe-windows` artifact; it holds `scribe.exe` and the `chrome-extension` folder. Tagged versions (`v*`) land on the Releases page with `scribe.exe` on its own and a zip that also holds the `chrome-extension` folder.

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

`scripts/browser-test.ps1` does the same for a browser tab: it opens Edge with a throwaway profile and the helper loaded, puts Notepad in front, types into the tab, then minimizes Edge and types some more. Run it from the folder that holds `scribe.exe` and `chrome-extension`. Chrome itself no longer lets a command line load an extension, so the script can't test Chrome; pass `-Browser` with the path to Brave or another Chromium browser if you want.

`scripts/multi-test.ps1` runs two Scribes at once, each typing into its own Edge tab, and checks both.

## Good to know

- Windows can't let a normal app type into a program running as administrator. To type into one of those, run Scribe as administrator too.
- Plenty of websites, exams and paid-work platforms don't allow automated typing. Check their rules before pointing Scribe at them.
- On a dark taskbar the icon is a black quill on a transparent background, so it can be hard to see.
