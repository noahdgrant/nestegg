// The shell: builds the page from the layout, hosts each mod's UI in a
// sandboxed iframe, and carries their requests to the API. Mod frames never
// see the token; the shell adds their mod id to every call, and the server
// checks that mod's permissions.
"use strict";

const token = document.querySelector('meta[name="nestegg-token"]').content;
let current = null; // { layout, layout_error, views, problems }
const frames = []; // [{ modId, frame }]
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
  for (const e of out?.mod_errors || []) toast(`${e.mod_id}: ${e.message}`);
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
  for (const p of current.problems) lines.push(`Mod ${p.mod_id}: ${p.message.split("\n")[0]}`);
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

function renderPage() {
  const page = current.layout.pages.find((p) => p.id === pageId());
  const main = document.getElementById("page");
  main.style.gridTemplateColumns =
    page.columns || `repeat(${Math.max(1, page.regions.length)}, minmax(0, 1fr))`;
  frames.length = 0;
  const children = page.regions.map((region) => {
    const view = current.views.find((v) => v.id === region.mod);
    if (!view) {
      const problem = current.problems.find((p) => p.mod_id === region.mod);
      return problem
        ? errorCard(`${region.mod} failed to load`, problem.message)
        : errorCard(`No mod "${region.mod}"`, "Install it in the mods folder, or remove it from the layout.");
    }
    const frame = document.createElement("iframe");
    frame.className = "region";
    frame.title = view.name;
    frame.sandbox = "allow-scripts allow-forms allow-modals";
    frame.src = `/mods/${encodeURIComponent(view.id)}/${view.ui}`;
    frames.push({ modId: view.id, frame });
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
}

window.addEventListener("hashchange", () => {
  renderNav();
  renderPage();
});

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
  if (!entry || !m || m.nestegg !== 1 || !m.id) return;
  const reply = (payload) => ev.source.postMessage({ nestegg: 1, id: m.id, ...payload }, "*");
  const base = `/mod/${encodeURIComponent(entry.modId)}`;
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
        toastOnce(`${entry.modId}: ${message}`);
        await api(`${base}/error`, { message, source: args.source || "", line: args.line || 0 });
        break;
      }
      case "size":
        window.__nesteggSizes = window.__nesteggSizes || {};
        window.__nesteggSizes[entry.modId] = { content: Number(args.content), frame: Number(args.frame) };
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
  if (m.type === "data") broadcast({ type: "data" });
  if (m.type === "reload") load();
};

load();
