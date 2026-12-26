// node --test scripts/web/test_offline_update.mjs
// Run the page's update handler and sw.js without a browser, packages or a network.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const read = (file) => readFileSync(new URL("../../web/" + file, import.meta.url), "utf8");
const update = read("index.html").match(/<script id="worker-update">([\s\S]*?)<\/script>/)[1];
const script = read("sw.js");
const scope = "https://example.invalid/draw/";

function target(properties = {}) {
  const events = new Map();
  return {
    ...properties,
    addEventListener(name, listener) { events.set(name, listener); },
    emit(name, event) { events.get(name)(event); },
  };
}

function editor(controller, waiting = null) {
  const workers = target({ controller });
  const registration = target({ waiting });
  const panel = { hidden: true };
  const status = {};
  const refresh = target();
  const later = target();
  const ids = { "app-update": panel, "update-status": status, "update-refresh": refresh, "update-later": later };
  const state = { reloads: 0, accepted: false, timer: null };
  vm.runInNewContext(update + "\nwatchForUpdate(registration);", {
    registration,
    navigator: { serviceWorker: workers },
    document: { getElementById: (key) => ids[key] },
    window: { confirm: () => state.accepted, location: { reload: () => state.reloads++ } },
    setTimeout(callback) { state.timer = callback; },
    clearTimeout() { state.timer = null; },
  });
  function control(worker) {
    workers.controller = worker;
    workers.emit("controllerchange");
  }
  return { panel, status, refresh, later, workers, registration, state, control };
}

test("first install, including claiming the page, is silent", () => {
  const installing = target();
  const page = editor(null);
  page.registration.installing = installing;
  page.registration.emit("updatefound");
  page.registration.waiting = installing;
  installing.emit("statechange");
  assert.ok(page.panel.hidden);
  page.registration.waiting = null;
  page.control(installing);
  assert.equal(page.state.reloads, 0);
});

test("an update is offered only once it waits; Later keeps the editor open", () => {
  const waiting = target();
  const page = editor({});
  page.registration.installing = waiting;
  page.registration.emit("updatefound");
  waiting.emit("statechange");
  assert.ok(page.panel.hidden);
  page.registration.waiting = waiting;
  waiting.emit("statechange");
  assert.ok(!page.panel.hidden);
  page.later.emit("click");
  waiting.emit("statechange");
  assert.ok(page.panel.hidden);
  page.control(waiting);
  assert.equal(page.state.reloads, 0);
});

test("an already waiting worker needs confirmation; only the requester reloads once", () => {
  const messages = [];
  const waiting = { postMessage: (message) => messages.push(message) };
  const page = editor({}, waiting);
  const other = editor({}, waiting);
  assert.ok(!page.panel.hidden);
  page.refresh.emit("click");
  assert.equal(messages.length, 0);
  page.state.accepted = true;
  page.refresh.emit("click");
  page.refresh.emit("click");
  assert.deepEqual(messages, ["tracedraw:refresh"]);
  page.control({});
  assert.equal(page.state.reloads, 0);
  page.control(waiting);
  page.control(waiting);
  other.control(waiting);
  assert.equal(page.state.reloads, 1);
  assert.equal(other.state.reloads, 0);
  // If beforeunload cancelled navigation, retry without reactivating.
  page.refresh.emit("click");
  assert.equal(page.state.reloads, 2);
  assert.equal(messages.length, 1);
});

test("another editor, a timeout or a superseded offer cannot cause a late reload", () => {
  const waiting = { postMessage() {} };
  const page = editor({}, waiting);
  page.state.accepted = true;
  page.refresh.emit("click");
  const blocked = { data: "tracedraw:other-editors" };
  page.workers.emit("message", { ...blocked, source: {} });
  assert.ok(page.refresh.disabled);
  page.workers.emit("message", { ...blocked, source: waiting });
  assert.ok(!page.refresh.disabled);
  assert.match(page.status.textContent, /其他/);
  page.refresh.emit("click");
  page.state.timer();
  page.control(waiting);
  assert.equal(page.state.reloads, 0);
  const replaced = editor({}, waiting);
  replaced.registration.waiting = {};
  replaced.state.accepted = true;
  replaced.refresh.emit("click");
  assert.equal(replaced.state.timer, null);
});

test("a damaged update or a worker lost during confirmation keeps the previous page usable", () => {
  const waiting = { postMessage() {} };
  const page = editor({}, waiting);
  page.state.accepted = true;
  page.refresh.emit("click");
  page.workers.emit("message", { data: "tracedraw:incomplete", source: waiting });
  assert.match(page.status.textContent, /不完整/);
  assert.ok(!page.refresh.disabled);
  waiting.postMessage = () => { throw Error("worker replaced"); };
  page.refresh.emit("click");
  assert.equal(page.state.timer, null);
  assert.ok(!page.refresh.disabled);
  page.control(waiting);
  assert.equal(page.state.reloads, 0);
});

// Cache.addAll commits all entries together. A missing file rejects the
// installation. Any accidental network fetch during a visit fails this test.
function worker(build, storage = new Map(), missing = "", root = scope) {
  const absolute = (path) => new URL(path, root).href;
  const deployed = (id, version = "1.0") => script.replaceAll("@BUILD@", id).replaceAll("@VERSION@", version);
  const cache = {
    async keys() { return [...storage.keys()]; },
    async has(key) { return storage.has(key); },
    async delete(key) { return storage.delete(key); },
    async open(key) {
      if (!storage.has(key)) storage.set(key, new Map());
      const files = storage.get(key);
      return {
        async addAll(requests) {
          assert.ok(requests.every((r) => r.cache === "reload"));
          if (missing && requests.some((r) => r.url.endsWith(missing))) throw Error("missing " + missing);
          self.downloads++;
          for (const { url } of requests) {
            if (self.publish && url.endsWith("tracedraw_bg.wasm")) self.online = self.publish;
            files.set(url, self.online);
          }
        },
        async put(path, response) { files.set(absolute(path), response); },
        async delete(path) { return files.delete(absolute(path)); },
        async keys() { return [...files.keys()].map((url) => ({ url })); },
        async match(path) { return files.get(absolute(path)); },
      };
    },
  };
  const serviceWorker = {};
  const self = target({
    location: { href: absolute("sw.js") }, serviceWorker, online: build, updates: 0, requests: [], downloads: 0,
    registration: { scope: root, waiting: serviceWorker, update() { self.updates++; } },
    skips: 0, skipWaiting() { self.skips++; },
    windows: [], clients: {
      claim() {},
      async matchAll(options) {
        assert.ok(options.includeUncontrolled && options.type === "window");
        return self.windows;
      },
    },
  });
  vm.runInNewContext(deployed(build), {
    self, caches: cache, URL,
    Request: class { constructor(path, options) { this.url = absolute(path); this.cache = options.cache; } },
    Response: class {
      constructor(body, { status = 200 } = {}) { this.body = body; this.status = status; }
      static error() { return "unavailable"; }
    },
    async fetch(path, options) {
      self.requests.push(path);
      assert.equal(path, "sw.js");
      assert.equal(options.cache, "no-store");
      if (!self.online) throw Error("offline");
      return { ok: true, text: async () => deployed(self.online, self.version) };
    },
  });
  const dispatch = (name, properties = {}) => {
    let result;
    const receive = (promise) => { result = promise; };
    self.emit(name, { ...properties, waitUntil: receive, respondWith: receive });
    return result;
  };
  const visit = (path) => dispatch("fetch", { request: { method: "GET", url: absolute(path) } });
  return { self, dispatch, visit };
}

test("a waiting worker requires the only editor's explicit request, including installed windows", async () => {
  const files = new Map();
  const { self, dispatch } = worker("B", files);
  const replies = [];
  const source = { id: "1", type: "window", url: scope + "?file=a", postMessage: (m) => replies.push(m) };
  const second = { id: "2", type: "window", url: scope + "index.html#b" };
  const help = { id: "3", type: "window", url: scope + "help/" };
  const ask = { source, data: "tracedraw:refresh" };
  await dispatch("install");
  self.windows = [source, second];
  await dispatch("message", ask);
  assert.deepEqual(replies, ["tracedraw:other-editors"]);
  self.windows = [source, help];
  await dispatch("message", { ...ask, source: help });
  await dispatch("message", { source, data: "foo" });
  self.registration.waiting = null;
  await dispatch("message", ask);
  assert.equal(self.skips, 0);
  self.registration.waiting = self.serviceWorker;
  self.windows = [second];
  await dispatch("message", ask);
  assert.equal(self.skips, 0);
  self.windows = [source];
  files.clear();
  await dispatch("message", ask);
  assert.equal(self.skips, 0);
  assert.equal(replies.at(-1), "tracedraw:incomplete");
  await dispatch("install");
  await dispatch("message", ask);
  assert.equal(self.skips, 1);
});

test("offline visits stay on one build through a failed install, waiting and activation", async () => {
  const files = new Map([["tracedraw-fonts", new Map()], ["tracedraw-shell-other", new Map([["https://example.invalid/other/", "Z"]])]]);
  const a = worker("A", files);
  const b = worker("B", files);
  const check = async (app, expected) => {
    for (const path of ["", "index.html", "tracedraw.js", "tracedraw_bg.wasm"]) {
      assert.equal(await app.visit(path), expected);
    }
    assert.equal(await app.visit("help/"), undefined);
    assert.deepEqual(app.self.requests, []);
  };
  await a.dispatch("install");
  a.self.requests.length = 0;
  a.self.online = null;
  await a.dispatch("activate");
  await assert.rejects(worker("bad", files, "tracedraw_bg.wasm").dispatch("install"), /missing/);
  await check(a, "A");
  await b.dispatch("install");
  b.self.requests.length = 0;
  b.self.online = null;
  assert.equal(b.self.skips, 0);
  await check(a, "A");
  await b.dispatch("activate");
  await check(b, "B");
  assert.equal(files.size, 3);
  assert.ok(files.has("tracedraw-fonts") && files.has("tracedraw-shell-other"));
  const shell = [...files.values()].find((entries) => entries.get(scope) === "B");
  shell.delete(scope + "tracedraw_bg.wasm");
  assert.equal(await b.visit("tracedraw_bg.wasm"), "unavailable");
});

test("an incomplete offline shell can be repaired only in full from the same build", async () => {
  const files = new Map();
  const app = worker("A", files);
  await app.dispatch("install");
  app.self.online = null;
  app.self.requests.length = 0;
  const shell = [...files.values()][0];
  shell.delete(scope + "tracedraw.js");
  const offline = await app.visit("");
  assert.equal(offline.status, 503);
  assert.match(offline.body, /重试/);
  app.self.online = "B";
  assert.equal((await app.visit("index.html")).status, 503);
  assert.equal(app.self.updates, 1);
  assert.equal(await app.visit("tracedraw.js"), "unavailable");
  app.self.online = "A";
  shell.delete(scope);
  assert.equal(await app.visit(""), "A");
  assert.equal(await app.visit("tracedraw.js"), "A");
  assert.deepEqual(app.self.requests, ["sw.js", "sw.js", "sw.js", "sw.js"]);
});

test("activation leaves nested, mixed and empty caches alone and retires this scope's old shell", async () => {
  const child = scope + "demo/";
  const files = new Map([
    ["tracedraw-shell-child", new Map([[child, "A"], [child + "index.html", "A"]])],
    ["tracedraw-shell-A:" + child, new Map([[scope, "A"]])],
    ["tracedraw-shell-mixed", new Map([[scope, "A"], [child, "A"]])],
    ["tracedraw-shell-empty", new Map()],
    ["tracedraw-shell-legacy", new Map([[scope, "A"], [scope + "lang/zh-CN.toml", "中文"]])],
  ]);
  const app = worker("B", files);
  await app.dispatch("install");
  await app.dispatch("activate");
  assert.equal(files.get("tracedraw-shell-child")?.get(child), "A");
  assert.ok(files.has("tracedraw-shell-A:" + child));
  assert.equal(files.get("tracedraw-shell-mixed")?.get(child), "A");
  assert.ok(files.has("tracedraw-shell-empty"));
  assert.ok(!files.has("tracedraw-shell-legacy"));
});

test("the same build in two scopes can be upgraded independently", async () => {
  const files = new Map();
  const child = worker("A", files, "", scope + "demo/");
  const parent = worker("A", files);
  await child.dispatch("install");
  await parent.dispatch("install");
  assert.equal(files.size, 2);
  const update = worker("B", files);
  await update.dispatch("install");
  await update.dispatch("activate");
  assert.equal(files.size, 2);
  child.self.online = update.self.online = null;
  assert.equal(await child.visit(""), "A");
  assert.equal(await update.visit(""), "B");
});

test("a stale installer cannot download assets from a different build", async () => {
  const app = worker("A");
  app.self.online = "B";
  await assert.rejects(app.dispatch("install"));
  assert.equal(app.self.downloads, 0);
  app.self.online = "A";
  app.self.version = "2.0";
  await assert.rejects(app.dispatch("install"));
  assert.equal(app.self.downloads, 0);
});

test("a deploy during installation cannot replace the active offline editor", async () => {
  const files = new Map();
  const active = worker("A", files);
  await active.dispatch("install");
  active.self.online = null;
  const update = worker("B", files);
  update.self.publish = "C";
  await assert.rejects(update.dispatch("install"));
  assert.equal(update.self.downloads, 1);
  assert.equal(await active.visit(""), "A");
  assert.equal(await active.visit("tracedraw_bg.wasm"), "A");
  assert.equal(files.size, 1);
});

test("a deploy during a repair cannot expose mixed scripts, even after a worker restart", async () => {
  const files = new Map();
  const app = worker("A", files);
  await app.dispatch("install");
  const installRequests = [...app.self.requests];
  const shell = [...files.values()][0];
  shell.delete(scope + "tracedraw.js");
  app.self.publish = "B";
  assert.equal((await app.visit("")).status, 503);
  assert.deepEqual(installRequests, ["sw.js", "sw.js"]);
  assert.equal(app.self.updates, 1);
  const restarted = worker("A", files);
  restarted.self.online = null;
  assert.equal((await restarted.visit("")).status, 503);
  assert.equal(await restarted.visit("tracedraw.js"), "unavailable");
  assert.equal(await restarted.visit("tracedraw_bg.wasm"), "unavailable");
  restarted.self.online = "A";
  const pages = await Promise.all([restarted.visit(""), restarted.visit("index.html")]);
  assert.deepEqual(pages, ["A", "A"]);
  assert.equal(restarted.self.downloads, 1);
  assert.equal(await restarted.visit("tracedraw_bg.wasm"), "A");
});

test("first control replays only startup languages and fonts from this editor", () => {
  const assets = [];
  const serviceWorker = target({ controller: null });
  const entry = (path, extra = {}) => ({
    name: new URL(path, scope).href,
    startTime: 9, initiatorType: "fetch", responseStatus: 200, ...extra,
  });
  let observe, timeout, closed = false;
  const list = [
    entry("lang/zh-CN.toml"), entry("fonts/fonts.json"), entry("lang/zh-CN.toml"),
    entry("fonts/catalog.json", { responseStatus: 404 }),
    entry("https://example.net/draw/fonts/f.ttf"), entry("../fonts/f.ttf"),
    entry("fonts/f.ttf?other"), entry("fonts/name.txt"), entry("lang/en.toml", { workerStart: 3 }),
    entry("tracedraw_bg.wasm"), entry("fonts/late.ttf", { startTime: 11 }),
  ];
  vm.runInNewContext(update, {
    URL, navigator: { serviceWorker }, location: { href: scope + "index.html" },
    performance: { now: () => 10, getEntriesByType: () => list },
    PerformanceObserver: class {
      constructor(callback) { observe = callback; }
      observe() {}
      disconnect() { closed = true; }
    },
    async fetch(url, options) { assets.push([url, options.mode, options.cache, options.redirect]); },
    setTimeout(callback) { timeout = callback; },
  });
  assert.deepEqual(assets, []);
  serviceWorker.controller = {};
  serviceWorker.emit("controllerchange");
  observe({ getEntries: () => [entry("fonts/NotoSansSC-VF.ttf"), ...list] });
  timeout();
  assert.ok(closed);
  assert.deepEqual(assets, ["lang/zh-CN.toml", "fonts/fonts.json", "fonts/NotoSansSC-VF.ttf"]
    .map((s) => [scope + s, "same-origin", "force-cache", "error"]));
});
