// The shell: builds the page from the layout, hosts each plugin's UI in a
// sandboxed iframe, and carries their requests to the API. Plugin frames never
// see the token; the shell adds their plugin id to every call, and the server
// checks that plugin's permissions.
"use strict";

const token = document.querySelector('meta[name="nestegg-token"]').content;
let current = null; // { layout, layout_error, views, problems }
const frames = []; // [{ pluginId, frame }]
let state = loadState();

function loadState() {
  try {
    return JSON.parse(sessionStorage.getItem("nestegg-state") || "{}");
  } catch {
    return {};
  }
}

function saveState() {
  try {
    sessionStorage.setItem("nestegg-state", JSON.stringify(state));
  } catch {
    /* storage unavailable: state lasts until reload */
  }
}

async function api(path, body) {
  const res = await fetch("/api" + path, {
    method: body === undefined ? "GET" : "POST",
    headers: { "content-type": "application/json", "x-nestegg-token": token },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const json = await res.json().catch(() => ({ error: res.statusText }));
  if (!res.ok) throw new Error(json.error || res.statusText);
  return json;
}

function toast(message, kind = "error") {
  const el = document.createElement("div");
  el.className = `toast ${kind}`;
  el.textContent = message;
  el.addEventListener("click", () => el.remove());
  document.getElementById("toasts").append(el);
  setTimeout(() => el.remove(), kind === "error" ? 9000 : 3500);
}

function reportOutcome(out) {
  for (const e of out?.plugin_errors || []) toast(`${e.plugin_id}: ${e.message}`);
}

function pageId() {
  const id = decodeURIComponent(location.hash.slice(1));
  const pages = current.layout.pages;
  return pages.some((p) => p.id === id) ? id : pages[0].id;
}

function renderBanner() {
  const b = document.getElementById("banner");
  const lines = [];
  if (current.layout_error) lines.push(`Layout not applied: ${current.layout_error}`);
  for (const p of current.problems) lines.push(`Plugin ${p.plugin_id}: ${p.message.split("\n")[0]}`);
  b.hidden = lines.length === 0;
  b.replaceChildren(...lines.map((l) => Object.assign(document.createElement("div"), { textContent: l })));
}

function renderNav() {
  document.getElementById("brand").textContent = current.layout.title || "Nestegg";
  document.title = current.layout.title || "Nestegg";
  const active = pageId();
  const nav = document.getElementById("nav");
  nav.replaceChildren(
    ...current.layout.pages.map((p) => {
      const a = document.createElement("a");
      a.href = "#" + encodeURIComponent(p.id);
      a.textContent = p.title;
      if (p.id === active) a.setAttribute("aria-current", "page");
      return a;
    }),
  );
}

function errorCard(title, detail) {
  const card = document.createElement("section");
  card.className = "region error-card";
  const h = document.createElement("h2");
  h.textContent = title;
  const p = document.createElement("pre");
  p.textContent = detail;
  card.append(h, p);
  return card;
}

function offCard(plugin) {
  const card = document.createElement("section");
  card.className = "region off-card";
  const h = document.createElement("h2");
  h.textContent = `${plugin.name} is turned off`;
  const p = document.createElement("p");
  p.className = "muted";
  p.textContent = "Its page shows here when it's on.";
  const btn = document.createElement("button");
  btn.className = "btn primary";
  btn.textContent = `Turn on ${plugin.name}`;
  btn.addEventListener("click", () => setPluginOn(plugin.id, true));
  card.append(h, p, btn);
  return card;
}

function renderPage() {
  const page = current.layout.pages.find((p) => p.id === pageId());
  const main = document.getElementById("page");
  main.style.gridTemplateColumns =
    page.columns || `repeat(${Math.max(1, page.regions.length)}, minmax(0, 1fr))`;
  frames.length = 0;
  const children = page.regions.map((region) => {
    const view = current.views.find((v) => v.id === region.plugin);
    const off = current.turned_off?.find((p) => p.id === region.plugin);
    if (!view && off) return offCard(off);
    if (!view) {
      const problem = current.problems.find((p) => p.plugin_id === region.plugin);
      return problem
        ? errorCard(`${region.plugin} failed to load`, problem.message)
        : errorCard(`No plugin "${region.plugin}"`, "Install it in the plugins folder, or remove it from the layout.");
    }
    const frame = document.createElement("iframe");
    frame.className = "region";
    frame.title = view.name;
    frame.sandbox = "allow-scripts allow-forms allow-modals";
    frame.src = `/plugins/${encodeURIComponent(view.id)}/${view.ui}`;
    frames.push({ pluginId: view.id, frame });
    return frame;
  });
  main.replaceChildren(...children);
}

function broadcast(msg) {
  for (const f of frames) f.frame.contentWindow?.postMessage({ nestegg: 1, ...msg }, "*");
}

async function load() {
  try {
    current = await api("/state");
  } catch (e) {
    toast(`Could not reach Nestegg: ${e.message}`);
    return;
  }
  renderBanner();
  renderNav();
  renderPage();
  askForCurrency();
}

// First run: a new book starts in USD, so ask which currency it's kept in.
// "Later" puts the question off until the next visit.
const REGION_CURRENCY = {
  US: "USD", CA: "CAD", GB: "GBP", AU: "AUD", NZ: "NZD", JP: "JPY", CH: "CHF", IN: "INR",
  MX: "MXN", BR: "BRL", SE: "SEK", NO: "NOK", DK: "DKK", ZA: "ZAR", SG: "SGD", HK: "HKD",
  CN: "CNY", KR: "KRW", PL: "PLN", CZ: "CZK", HU: "HUF", IL: "ILS", PH: "PHP",
};
const EURO = "AT BE CY DE EE ES FI FR GR HR IE IT LT LU LV MT NL PT SI SK".split(" ");
// `nestegg screenshot` opens the shell with ?nosetup so the question doesn't
// cover the pages it captures.
let askedForCurrency = new URLSearchParams(location.search).has("nosetup");

function guessCurrency() {
  try {
    const region = new Intl.Locale(navigator.language).maximize().region;
    return EURO.includes(region) ? "EUR" : REGION_CURRENCY[region] || "USD";
  } catch {
    return "USD";
  }
}

function askForCurrency() {
  const dialog = document.getElementById("setup");
  if (askedForCurrency || !current.book?.needs_currency || dialog.open) return;
  askedForCurrency = true;
  const select = document.getElementById("setup-currency");
  let codes = ["USD", "CAD", "EUR", "GBP", "AUD", "NZD", "JPY", "CHF"];
  try {
    codes = Intl.supportedValuesOf("currency");
  } catch {
    /* older browser: the short list */
  }
  let names = null;
  try {
    names = new Intl.DisplayNames([navigator.language], { type: "currency" });
  } catch {
    /* codes alone */
  }
  const guess = guessCurrency();
  select.replaceChildren(
    ...codes.map((code) => {
      const name = names?.of(code);
      const opt = new Option(name && name !== code ? `${code} — ${name}` : code, code);
      opt.selected = code === guess;
      return opt;
    }),
  );
  dialog.showModal();
}

document.getElementById("setup-later").addEventListener("click", () => document.getElementById("setup").close());
document.getElementById("setup-form").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const currency = document.getElementById("setup-currency").value;
  try {
    await api("/book/currency", { currency });
    document.getElementById("setup").close();
    toast(`Your book is in ${currency}`, "info");
    await load(); // pages show money in the new currency
  } catch (e) {
    toast(e.message);
  }
});

// Something else set the currency or recorded a transaction (say, a GnuCash
// import from the command line): the question no longer applies.
async function recheckCurrency() {
  const dialog = document.getElementById("setup");
  if (!dialog.open) return;
  try {
    const state = await api("/state");
    if (!state.book?.needs_currency) dialog.close();
  } catch {
    /* keep asking */
  }
}

window.addEventListener("hashchange", () => {
  renderNav();
  renderPage();
});

// Scripted steps for `nestegg screenshot`: {click}, {fill} run in a region
// (the first that has a match, or `plugin`), {state: {key: value}} sets shared
// page state. Resolves to what happened; rejects with why it failed.
let actSeq = 0;
const actPending = new Map();
window.__nesteggAct = async (step) => {
  if (step.state) {
    for (const [key, value] of Object.entries(step.state)) {
      state[key] = value;
      broadcast({ type: "state", key, value });
    }
    saveState();
    return "state set";
  }
  let targets = frames.filter((f) => !step.plugin || f.pluginId === step.plugin);
  if (!targets.length) throw new Error(step.plugin ? `no region shows plugin "${step.plugin}"` : "no regions on this page");
  const send = (frame, step) => {
    const actId = ++actSeq;
    return new Promise((resolve) => {
      actPending.set(actId, resolve);
      frame.contentWindow.postMessage({ nestegg: 1, type: "act", actId, step }, "*");
      setTimeout(() => resolve({ error: "no reply (does the page load /kit/kit.js?)" }), 2000);
    }).finally(() => actPending.delete(actId));
  };
  if (targets.length > 1) {
    const counts = await Promise.all(targets.map((t) => send(t.frame, { ...step, probe: true })));
    const matching = targets.filter((_, i) => Number(counts[i].ok) > 0);
    if (matching.length > 1) {
      const names = matching.map((t) => `"${t.pluginId}"`).join(", ");
      throw new Error(`matches in several regions (${names}); add "plugin" to the step to pick one`);
    }
    if (matching.length === 1) targets = matching;
  }
  const errors = [];
  for (const { pluginId, frame } of targets) {
    const reply = await send(frame, step);
    if ("ok" in reply) return `${pluginId}: ${reply.ok}`;
    errors.push(`${pluginId}: ${reply.error}`);
  }
  throw new Error(errors.join("; "));
};

// A page stuck in an error loop would bury everything else in toasts.
const recentErrors = new Map();
function toastOnce(message) {
  const now = Date.now();
  if (now - (recentErrors.get(message) || 0) < 10000) return;
  recentErrors.set(message, now);
  toast(message);
}

window.addEventListener("message", async (ev) => {
  const entry = frames.find((f) => f.frame.contentWindow === ev.source);
  const m = ev.data;
  if (entry && m && m.nestegg === 1 && m.actReply) {
    actPending.get(m.actReply)?.(m);
    return;
  }
  if (!entry || !m || m.nestegg !== 1 || !m.id) return;
  const reply = (payload) => ev.source.postMessage({ nestegg: 1, id: m.id, ...payload }, "*");
  const base = `/plugin/${encodeURIComponent(entry.pluginId)}`;
  const args = m.args || {};
  try {
    let result = null;
    switch (m.op) {
      case "hello":
        result = { state };
        break;
      case "query":
        result = await api(`${base}/query`, { sql: args.sql });
        break;
      case "action": {
        const out = await api(`${base}/action`, { name: args.name, args: args.args });
        reportOutcome(out);
        result = out.result.result;
        break;
      }
      case "command": {
        const out = await api(`${base}/command`, { command: args.command, args: args.args });
        reportOutcome(out);
        result = out.result;
        break;
      }
      case "import": {
        const out = await api(`${base}/import`, args);
        reportOutcome(out);
        result = out.result.result;
        break;
      }
      case "setState":
        state[args.key] = args.value;
        saveState();
        broadcast({ type: "state", key: args.key, value: args.value });
        break;
      case "error": {
        const where = args.source ? ` (${args.source.split("/").pop()}:${args.line})` : "";
        const message = `${args.message}${where}`;
        toastOnce(`${entry.pluginId}: ${message}`);
        await api(`${base}/error`, { message, source: args.source || "", line: args.line || 0 });
        break;
      }
      case "size":
        window.__nesteggSizes = window.__nesteggSizes || {};
        window.__nesteggSizes[entry.pluginId] = { content: Number(args.content), frame: Number(args.frame) };
        break;
      case "toast":
        toast(String(args.message), args.kind === "error" ? "error" : "info");
        break;
      default:
        throw new Error(`unknown request "${m.op}"`);
    }
    reply({ ok: result });
  } catch (e) {
    reply({ error: e.message });
  }
});

document.getElementById("undo").addEventListener("click", async () => {
  try {
    const r = await api("/undo", {});
    toast(`Undid ${r.undone.length} change${r.undone.length === 1 ? "" : "s"}`, "info");
  } catch (e) {
    toast(e.message);
  }
});

const events = new EventSource(`/api/events?token=${encodeURIComponent(token)}`);
events.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.type === "data") {
    broadcast({ type: "data" });
    recheckCurrency();
  }
  if (m.type === "reload") {
    load();
    refreshPluginsPane();
  }
};

load();

// ---- Plugins pane ------------------------------------------------------------

const KIND_TEXT = {
  parser: "Reads bank files",
  classifier: "Sorts transactions",
  job: "Runs in the background",
  view: "Has a page",
};

function pluginSummary(p) {
  const parts = (p.kinds || []).map((k) => KIND_TEXT[k]).filter(Boolean);
  if (p.ui && !p.kinds?.includes("view")) parts.push("Has a page");
  if (p.events?.length) parts.push("Reacts to changes");
  if (p.version) parts.push(`v${p.version}`);
  parts.push(p.id);
  return parts.join(" · ");
}

function pluginItem(p) {
  const li = document.createElement("li");
  if (p.status !== "on") li.className = "off";
  const top = document.createElement("div");
  top.className = "plugin-top";
  const name = Object.assign(document.createElement("span"), { className: "name", textContent: p.name });
  top.append(name);
  if (p.default) top.append(Object.assign(document.createElement("span"), { className: "tag", textContent: "Built in" }));
  if (p.status === "failed") {
    top.append(Object.assign(document.createElement("span"), { className: "tag failed", textContent: "Didn't load" }));
  }
  const sw = document.createElement("input");
  sw.type = "checkbox";
  sw.className = "switch";
  sw.setAttribute("role", "switch");
  sw.checked = p.status !== "off";
  sw.setAttribute("aria-label", `${p.name} on`);
  sw.title = sw.checked ? `Turn ${p.name} off` : `Turn ${p.name} on`;
  sw.addEventListener("change", async () => {
    sw.disabled = true;
    await setPluginOn(p.id, sw.checked);
  });
  top.append(sw);
  li.append(top);
  if (p.description) li.append(Object.assign(document.createElement("p"), { textContent: p.description }));
  if (p.error) li.append(Object.assign(document.createElement("pre"), { textContent: p.error }));
  for (const w of p.warnings || []) {
    li.append(Object.assign(document.createElement("p"), { className: "warning", textContent: w }));
  }
  li.append(Object.assign(document.createElement("p"), { className: "meta", textContent: pluginSummary(p) }));
  return li;
}

function renderPlugins(list) {
  const ul = document.getElementById("plugins-list");
  ul.replaceChildren(...(list.length ? list.map(pluginItem) : [Object.assign(document.createElement("li"), {
    className: "muted", textContent: "No plugins installed.",
  })]));
}

async function refreshPluginsPane() {
  const pane = document.getElementById("plugins-pane");
  if (!pane.open) return;
  try {
    renderPlugins((await api("/plugins")).plugins);
  } catch (e) {
    toast(e.message);
  }
}

async function setPluginOn(id, on) {
  try {
    const out = await api(`/plugins/${encodeURIComponent(id)}`, { on });
    renderPlugins(out.plugins);
    const p = out.plugins.find((x) => x.id === id);
    if (on && p?.status === "failed") toast(`${p.name} is on but didn't load: ${p.error.split("\n")[0]}`);
    else toast(`${p?.name || id} is ${on ? "on" : "off"}`, "info");
    await load(); // pages that show it, or showed it, change
  } catch (e) {
    toast(e.message);
    refreshPluginsPane();
  }
}

document.getElementById("plugins-open").addEventListener("click", async () => {
  const pane = document.getElementById("plugins-pane");
  pane.showModal();
  await refreshPluginsPane();
});
document.getElementById("plugins-close").addEventListener("click", () => document.getElementById("plugins-pane").close());
document.getElementById("plugins-pane").addEventListener("click", (ev) => {
  // A click on the backdrop lands on the dialog itself.
  if (ev.target === ev.currentTarget) ev.currentTarget.close();
});
