// The browser version's service worker: keeps the app shell (the page,
// the script, the WebAssembly module, the manifest and the icons) so the
// editor starts without a network once it has been opened once, and so
// the page can be installed on a tablet or a desktop as an app
// (docs/behavior/web.md, "Installing on a tablet").
//
// The build fills in @VERSION@ and @BUILD@ (a digest of the page, the
// script and the module; scripts/web/build.sh and CI). A new deploy
// changes this file, so the browser installs a new worker with a new
// cache, filled in one go from the deploy's own files: the page, script
// and module served to one visit always come from the same deploy, and
// a stale module is never served against a new script. The new worker
// waits for the old pages to close unless the only editor left asks
// to reload. Installation alone never replaces a running editor.
const VERSION = "@VERSION@";
const BUILD = "@BUILD@";
const SCOPE_SUFFIX = ":" + self.registration.scope;
const SHELL_CACHE = "tracedraw-shell-" + VERSION + "-" + BUILD + SCOPE_SUFFIX;
const READY = ".shell-ready";
// Fonts the page fetches from its font folder the first time text needs
// them (web/FONTS.md): kept across versions, their files are pinned.
const FONT_CACHE = "tracedraw-fonts";
// Relative to this file, which sits beside index.html.
const SHELL = [
  "./",
  "index.html",
  "tracedraw.js",
  "tracedraw_bg.wasm",
  "manifest.webmanifest",
  "icon-192.png",
  "icon-256.png",
  "icon-512.png",
];

// Detect a deploy that crosses the download. This checks the server's
// build stamp, not the integrity of each file on an inconsistent mirror.
async function sameBuild() {
  const response = await fetch("sw.js", { cache: "no-store", redirect: "error" });
  if (!response.ok) return false;
  const source = await response.text();
  return source.includes('const BUILD = "' + BUILD + '";') &&
    source.includes('const VERSION = "' + VERSION + '";');
}

async function storeShell(cache) {
  if (await complete(cache)) return true;
  if (!(await sameBuild())) return false;
  // addAll is atomic, but the server may change while it fetches. Do
  // not expose the replacement until the second check has succeeded,
  // even if the worker stops between writing and checking the files.
  await cache.delete(READY);
  await cache.addAll(SHELL.map((path) => new Request(path, { cache: "reload" })));
  if (!(await sameBuild())) return false;
  await cache.put(READY, new Response(null));
  return true;
}

self.addEventListener("install", (event) => {
  event.waitUntil((async () => {
    const fresh = !(await caches.has(SHELL_CACHE));
    try {
      const cache = await caches.open(SHELL_CACHE);
      if (!(await storeShell(cache))) throw Error("Offline build changed");
    } catch (error) {
      if (fresh) await caches.delete(SHELL_CACHE);
      throw error;
    }
  })());
});

// Older workers used unscoped names. A prefix alone also matches editors
// below this directory. Keep ambiguous, empty and shared caches intact.
function ourFile(entry) {
  if (!entry.url.startsWith(self.registration.scope)) return false;
  const path = entry.url.slice(self.registration.scope.length);
  return path === "" || path === READY || SHELL.includes(path) || /^lang\/[\w-]+\.toml$/.test(path);
}

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      const names = await caches.keys();
      await Promise.all(
        names
          .filter((name) => name.startsWith("tracedraw-shell-") && name !== SHELL_CACHE)
          .map(async (name) => {
            // CacheStorage is shared by every app under this origin.
            if (name.includes(":") && !name.endsWith(SCOPE_SUFFIX)) return;
            const entries = await (await caches.open(name)).keys();
            if (entries.length && entries.every(ourFile)) {
              await caches.delete(name);
            }
          })
      );
      await self.clients.claim();
    })()
  );
});

// A waiting worker does not yet control any windows. Count the editor
// windows in this scope, including installed apps, before taking over.
function isEditor(client) {
  if (client?.type !== "window") return false;
  const url = new URL(client.url);
  const page = url.origin + url.pathname;
  return page === self.registration.scope || page === self.registration.scope + "index.html";
}

async function complete(cache) {
  const stored = new Set((await cache.keys()).map((entry) => entry.url));
  return [...SHELL, READY].every((path) => stored.has(new URL(path, self.location.href).href));
}

self.addEventListener("message", (event) => {
  const page = event.source;
  if (event.data !== "tracedraw:refresh" || !isEditor(page) ||
      !self.registration.waiting || self.registration.waiting !== self.serviceWorker) return;
  event.waitUntil((async () => {
    if (!(await complete(await caches.open(SHELL_CACHE)))) {
      page.postMessage("tracedraw:incomplete");
      return;
    }
    const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    const editors = windows.filter(isEditor);
    if (editors.length !== 1 || editors[0].id !== page.id) {
      page.postMessage("tracedraw:other-editors");
      return;
    }
    await self.skipWaiting();
  })());
});

// Check the request names, without reading the module body, before
// serving the page. Recover a missing entry only as a whole same-build
// shell. If the server has moved on, let the normal installer handle it.
async function restoreShell(cache) {
  try {
    if (await storeShell(cache)) return true;
    await self.registration.update();
  } catch {
    // Offline, full storage or a missing file: offer a retry below.
  }
  return false;
}

let restoring;
async function fromShell(path) {
  const cache = await caches.open(SHELL_CACHE);
  // Concurrent navigations must share one repair and its readiness check.
  if (path === "./") restoring ??= restoreShell(cache).finally(() => { restoring = null; });
  if (path === "./" && !(await restoring)) {
    return new Response(`<!doctype html><html lang="zh-CN"><meta charset="utf-8">
      <meta name="viewport" content="width=device-width, initial-scale=1">
      <title>方寸 Draw 离线文件不完整</title>
      <h1>方寸 Draw 离线文件不完整</h1>
      <p>请联网后<a href="./">重试</a>。若已发布新版，请先保存图稿，关闭所有方寸 Draw 窗口后重新打开。</p>`,
      { status: 503, headers: { "Content-Type": "text/html; charset=utf-8" } });
  }
  const hit = await cache.match(path);
  if (hit && !(await cache.match(READY))) return Response.error();
  return hit || Response.error();
}

// An interface language's file (lang/<code>.toml, fetched when the
// editor starts in that language or it is chosen): kept in this deploy's
// shell cache the first time, so the language is there without a
// network; a new deploy, with a new cache, fetches it again.
async function languageFile(request) {
  const cache = await caches.open(SHELL_CACHE);
  const hit = await cache.match(request);
  if (hit) {
    return hit;
  }
  const response = await fetch(request);
  if (response.ok && response.status === 200) {
    await cache.put(request, response.clone());
  }
  return response;
}

// A font file: from the font cache, else fetched and kept.
async function fontFile(request) {
  const cache = await caches.open(FONT_CACHE);
  const hit = await cache.match(request);
  if (hit) {
    return hit;
  }
  const response = await fetch(request);
  if (response.ok && response.status === 200) {
    await cache.put(request, response.clone());
  }
  return response;
}

// The font folder's lists (fonts.json, catalog.json): the network's copy,
// kept for a start without one.
async function fontList(request) {
  const cache = await caches.open(FONT_CACHE);
  try {
    const response = await fetch(request);
    if (response.ok && response.status === 200) {
      await cache.put(request, response.clone());
    }
    return response;
  } catch (e) {
    const hit = await cache.match(request);
    if (hit) {
      return hit;
    }
    throw e;
  }
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") {
    return;
  }
  const url = new URL(request.url);
  const base = new URL("./", self.location.href);
  if (url.origin !== base.origin || !url.pathname.startsWith(base.pathname)) {
    return;
  }
  const path = url.pathname.slice(base.pathname.length);
  // Only the editor's own page: a Help page under help/ is a page of
  // its own and goes to the network below.
  if (path === "" || path === "index.html") {
    event.respondWith(fromShell("./"));
  } else if (SHELL.includes(path)) {
    event.respondWith(fromShell(path));
  } else if (path.startsWith("lang/") && path.endsWith(".toml")) {
    event.respondWith(languageFile(request));
  } else if (path.startsWith("fonts/")) {
    event.respondWith(path.endsWith(".json") ? fontList(request) : fontFile(request));
  }
  // Everything else (the Help pages, FONTS.md) goes to the network as usual.
});
