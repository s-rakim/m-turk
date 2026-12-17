// Scribe helper.
//
// Chrome won't take keystrokes posted to a window that isn't in front, so when
// Scribe is locked to a browser tab it sends each character here instead. We
// type it through the DevTools protocol, which goes through the same input path
// as a real keyboard and doesn't care which window has focus.
//
// Every Scribe window listens on its own port from 127.0.0.1:47321 upward and
// only accepts this extension's origin. We keep a socket to each of them.

const FIRST_PORT = 47321;
const PORTS = 8;
const RETRY_MS = 3000;
const PING_MS = 20000;

type ScribeRequest = {
  id: number;
  type: "active-tab" | "type" | "release" | "scan";
  tabId?: number;
  text?: string;
  /** Title of the browser window Scribe locked to. */
  hint?: string;
};

const sockets = new Map<number, WebSocket>();
let retry: ReturnType<typeof setTimeout> | undefined;
let scanning = false;

// Tabs we hold a debugger session on, and tabs where you hit "Cancel" on
// Chrome's debugging bar (we don't grab those again until Scribe lets go).
const attached = new Set<number>();
const cancelled = new Set<number>();

function connect(): void {
  void scan();
}

// Walk the ports in order and connect to any Scribe we aren't talking to yet.
// Scribes fill ports from the bottom, so two empty ports in a row means
// there's nobody further up. A new Scribe window also asks the ones already
// running to send us a "scan", so we find it straight away.
async function scan(): Promise<void> {
  if (scanning) return;
  scanning = true;
  clearTimeout(retry);
  try {
    let misses = 0;
    for (let port = FIRST_PORT; port < FIRST_PORT + PORTS && misses < 2; port++) {
      if (sockets.has(port) || (await open(port))) misses = 0;
      else misses++;
    }
  } finally {
    scanning = false;
    // Keep looking while no Scribe is running; once one is, it tells us
    // about new windows itself.
    if (sockets.size === 0) retry = setTimeout(connect, RETRY_MS);
  }
}

function open(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}`);
    let settled = false;
    const done = (ok: boolean) => {
      if (!settled) {
        settled = true;
        resolve(ok);
      }
    };
    ws.onmessage = (event) => void handle(ws, String(event.data));
    ws.onerror = () => done(false);
    ws.onclose = () => done(false);
    ws.onopen = () => {
      sockets.set(port, ws);
      // Traffic keeps the service worker awake while Scribe is running.
      const ping = setInterval(() => ws.readyState === WebSocket.OPEN && ws.send('{"type":"ping"}'), PING_MS);
      ws.onclose = () => {
        clearInterval(ping);
        if (sockets.get(port) === ws) sockets.delete(port);
        if (sockets.size === 0) retry = setTimeout(connect, RETRY_MS);
      };
      done(true);
    };
  });
}

async function handle(ws: WebSocket, raw: string): Promise<void> {
  let req: ScribeRequest;
  try {
    req = JSON.parse(raw);
  } catch {
    return;
  }
  if (req.type === "scan") {
    connect();
    return;
  }
  let reply: Record<string, unknown>;
  try {
    reply = { id: req.id, ok: true, ...(await run(req)) };
  } catch (err) {
    reply = { id: req.id, ok: false, error: err instanceof Error ? err.message : String(err) };
  }
  if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(reply));
}

async function run(req: ScribeRequest): Promise<Record<string, unknown>> {
  switch (req.type) {
    case "active-tab":
      return activeTab(req.hint ?? "");
    case "type":
      await typeText(need(req.tabId), req.text ?? "");
      return {};
    case "release":
      await release(need(req.tabId));
      return {};
    default:
      throw new Error(`unknown request ${String((req as { type?: unknown }).type)}`);
  }
}

function need(tabId: number | undefined): number {
  if (typeof tabId !== "number") throw new Error("no tab given");
  return tabId;
}

async function activeTab(hint: string): Promise<Record<string, unknown>> {
  // Window titles read "<tab title> - Google Chrome" (Edge adds "and N more
  // pages" and the profile), so the window's front tab is the one whose title
  // starts the hint. Longest match wins when titles overlap.
  const fronts = await chrome.tabs.query({ active: true, windowType: "normal" });
  let tab = fronts
    .filter((t) => t.title && hint.startsWith(t.title))
    .sort((a, b) => (b.title?.length ?? 0) - (a.title?.length ?? 0))[0];
  if (!tab) {
    const win = await chrome.windows.getLastFocused({ windowTypes: ["normal"] });
    [tab] = await chrome.tabs.query({ active: true, windowId: win.id });
  }
  if (!tab?.id) throw new Error("No tab is open in that window.");
  const url = tab.url ?? "";
  if (/^(chrome|edge|brave|vivaldi|opera|about|devtools|chrome-extension|extension):/i.test(url)) {
    throw new Error("The browser doesn't let extensions type into its own pages. Open a normal web page.");
  }
  if (/^https:\/\/(chrome\.google\.com\/webstore|chromewebstore\.google\.com|microsoftedge\.microsoft\.com\/addons)/i.test(url)) {
    throw new Error("Extensions can't type into the web store. Open a normal web page.");
  }
  cancelled.delete(tab.id);
  return { tabId: tab.id, title: tab.title ?? "" };
}

async function attach(tabId: number): Promise<void> {
  if (attached.has(tabId)) return;
  if (cancelled.has(tabId)) throw new Error("Typing was cancelled from the browser's debugging bar.");
  const target = { tabId };
  try {
    await chrome.debugger.attach(target, "1.3");
  } catch (err) {
    // After the service worker restarts we forget our own sessions, so try
    // taking it over once before giving up.
    if (!String(err).includes("already attached")) throw err;
    await chrome.debugger.detach(target).catch(() => {});
    await chrome.debugger.attach(target, "1.3");
  }
  attached.add(tabId);
  // Make the page believe it has focus, so editors keep their caret and
  // accept input while the browser is behind your movie.
  await cdp(tabId, "Emulation.setFocusEmulationEnabled", { enabled: true }).catch(() => {});
}

async function release(tabId: number): Promise<void> {
  cancelled.delete(tabId);
  if (!attached.delete(tabId)) return;
  await chrome.debugger.detach({ tabId }).catch(() => {});
}

chrome.debugger.onDetach.addListener((source, reason) => {
  if (source.tabId === undefined) return;
  attached.delete(source.tabId);
  if (reason === "canceled_by_user") cancelled.add(source.tabId);
});

chrome.tabs.onRemoved.addListener((tabId) => {
  attached.delete(tabId);
  cancelled.delete(tabId);
});

function cdp(tabId: number, method: string, params: Record<string, unknown>): Promise<unknown> {
  return chrome.debugger.sendCommand({ tabId }, method, params);
}

async function typeText(tabId: number, text: string): Promise<void> {
  await attach(tabId);
  for (const ch of text) await typeChar(tabId, ch);
}

async function typeChar(tabId: number, ch: string): Promise<void> {
  if (ch === "\r") return;
  if (ch === "\n") return press(tabId, { key: "Enter", code: "Enter", keyCode: 13, text: "\r" });
  if (ch === "\t") {
    await cdp(tabId, "Input.insertText", { text: "\t" });
    return;
  }
  const key = keyFor(ch);
  if (!key) {
    // Emoji and anything else a keyboard can't produce in one press.
    await cdp(tabId, "Input.insertText", { text: ch });
    return;
  }
  return press(tabId, key);
}

type Key = { key: string; code: string; keyCode: number; text: string; shift?: boolean };

async function press(tabId: number, k: Key): Promise<void> {
  const base = {
    key: k.key,
    code: k.code,
    windowsVirtualKeyCode: k.keyCode,
    nativeVirtualKeyCode: k.keyCode,
    modifiers: k.shift ? 8 : 0,
  };
  await cdp(tabId, "Input.dispatchKeyEvent", { type: "keyDown", text: k.text, unmodifiedText: k.text, ...base });
  await cdp(tabId, "Input.dispatchKeyEvent", { type: "keyUp", ...base });
}

const PUNCT: Record<string, [string, number, boolean]> = {
  " ": ["Space", 32, false],
  "-": ["Minus", 189, false], _: ["Minus", 189, true],
  "=": ["Equal", 187, false], "+": ["Equal", 187, true],
  "[": ["BracketLeft", 219, false], "{": ["BracketLeft", 219, true],
  "]": ["BracketRight", 221, false], "}": ["BracketRight", 221, true],
  "\\": ["Backslash", 220, false], "|": ["Backslash", 220, true],
  ";": ["Semicolon", 186, false], ":": ["Semicolon", 186, true],
  "'": ["Quote", 222, false], '"': ["Quote", 222, true],
  ",": ["Comma", 188, false], "<": ["Comma", 188, true],
  ".": ["Period", 190, false], ">": ["Period", 190, true],
  "/": ["Slash", 191, false], "?": ["Slash", 191, true],
  "`": ["Backquote", 192, false], "~": ["Backquote", 192, true],
  "!": ["Digit1", 49, true], "@": ["Digit2", 50, true], "#": ["Digit3", 51, true],
  $: ["Digit4", 52, true], "%": ["Digit5", 53, true], "^": ["Digit6", 54, true],
  "&": ["Digit7", 55, true], "*": ["Digit8", 56, true], "(": ["Digit9", 57, true],
  ")": ["Digit0", 48, true],
};

function keyFor(ch: string): Key | null {
  if (/^[a-z]$/.test(ch)) return { key: ch, code: `Key${ch.toUpperCase()}`, keyCode: ch.toUpperCase().charCodeAt(0), text: ch };
  if (/^[A-Z]$/.test(ch)) return { key: ch, code: `Key${ch}`, keyCode: ch.charCodeAt(0), text: ch, shift: true };
  if (/^[0-9]$/.test(ch)) return { key: ch, code: `Digit${ch}`, keyCode: ch.charCodeAt(0), text: ch };
  const p = PUNCT[ch];
  if (p) return { key: ch, code: p[0], keyCode: p[1], text: ch, shift: p[2] };
  // Accented letters and other single characters still go through as a key
  // press with text, which is what an IME or dead key would produce.
  if (ch.length === 1) return { key: ch, code: "", keyCode: 0, text: ch };
  return null;
}

// Service workers get shut down when idle; the alarm brings us back so we
// reconnect whenever Scribe starts.
chrome.alarms.create("scribe-reconnect", { periodInMinutes: 0.5 });
chrome.alarms.onAlarm.addListener(connect);
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
connect();
