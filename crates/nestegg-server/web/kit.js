// Nestegg UI kit for mod pages. Load it before your own script:
//   <link rel="stylesheet" href="/kit/kit.css">
//   <script src="/kit/kit.js"></script>
//
// Mod pages run sandboxed with no network access. Everything goes through
// `nestegg`, which asks the shell, which asks the server with this mod's
// permissions:
//   await nestegg.ready
//   nestegg.query(sql)                 rows from v_* / published / i_* views
//   nestegg.action(name, args)         actions listed in the manifest
//   nestegg.command(name, args)        this mod's own main.js commands
//   nestegg.importFile({account_id, file_name, text, mapping?, parser?})
//                                      needs "import.rows" permission
//   nestegg.state.get/set/on(key)      state shared by every region on the
//                                      page, e.g. the selected account_id
//   nestegg.onData(fn)                 called after any change to the book
//   nestegg.toast(message, kind?)
// Helpers: nestegg.el(tag, props, ...children), nestegg.svg(...) for SVG,
//          nestegg.money(cents) (a span), nestegg.moneyText(cents),
//          nestegg.parseMoney(text), nestegg.sqlNumber(value)
// Uncaught errors are shown to the user and listed by `nestegg check`.
"use strict";
(() => {
  let seq = 0;
  const pending = new Map();
  const stateListeners = new Map();
  const dataListeners = [];
  let state = {};

  function call(op, args) {
    return new Promise((resolve, reject) => {
      const id = ++seq;
      pending.set(id, { resolve, reject });
      parent.postMessage({ nestegg: 1, id, op, args }, "*");
    });
  }

  window.addEventListener("message", (ev) => {
    if (ev.source !== parent) return;
    const m = ev.data;
    if (!m || m.nestegg !== 1) return;
    if (m.id) {
      const p = pending.get(m.id);
      if (!p) return;
      pending.delete(m.id);
      if ("error" in m) p.reject(new Error(m.error));
      else p.resolve(m.ok);
    } else if (m.type === "state") {
      state[m.key] = m.value;
      for (const fn of stateListeners.get(m.key) || []) fn(m.value);
    } else if (m.type === "data") {
      for (const fn of dataListeners) fn();
    }
  });

  // Report uncaught errors so the user sees them and `nestegg check` lists
  // them for agents.
  const report = (message, source, line) =>
    call("error", { message: String(message), source: source || "", line: line || 0 }).catch(() => {});
  window.addEventListener("error", (e) => report(e.message, e.filename, e.lineno));
  window.addEventListener("unhandledrejection", (e) => {
    // Take the file and line from the first stack frame, "...(url:line:col)".
    const frame = /\(?(\S+):(\d+):\d+\)?\s*$/.exec(String(e.reason?.stack ?? "").split("\n")[1] ?? "");
    report(e.reason?.message ?? e.reason, frame?.[1], Number(frame?.[2] ?? 0));
  });

  // Tell the shell how tall the content is, so `nestegg screenshot` can say
  // when it doesn't fit the frame.
  const reportSize = () =>
    call("size", {
      content: document.documentElement.scrollHeight,
      frame: window.innerHeight,
    }).catch(() => {});
  window.addEventListener("load", () => {
    setTimeout(reportSize, 300);
    setTimeout(reportSize, 1000);
  });
  window.addEventListener("resize", () => setTimeout(reportSize, 200));

  const ready = call("hello").then((r) => {
    state = r?.state || {};
  });

  /** Build an element. props: class, text, on<event>, or any attribute. */
  function el(tag, props = {}, ...children) {
    const node = document.createElement(tag);
    for (const [k, v] of Object.entries(props || {})) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "class") node.className = v;
      else if (k === "text") node.textContent = v;
      else if (k.startsWith("on") && typeof v === "function") node.addEventListener(k.slice(2), v);
      else if (k === "value") node.value = v;
      else if (v === true) node.setAttribute(k, "");
      else node.setAttribute(k, String(v));
    }
    for (const c of children.flat()) {
      if (c === null || c === undefined || c === false) continue;
      node.append(c instanceof Node ? c : document.createTextNode(String(c)));
    }
    return node;
  }

  /** Build an SVG element, same props as el(). Use for charts. */
  function svg(tag, props = {}, ...children) {
    const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [k, v] of Object.entries(props || {})) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "class") node.setAttribute("class", v);
      else if (k === "text") node.textContent = v;
      else if (k.startsWith("on") && typeof v === "function") node.addEventListener(k.slice(2), v);
      else node.setAttribute(k, v === true ? "" : String(v));
    }
    for (const c of children.flat()) {
      if (c === null || c === undefined || c === false) continue;
      node.append(c instanceof Node ? c : document.createTextNode(String(c)));
    }
    return node;
  }

  const number = new Intl.NumberFormat(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 });

  /** "$1,234.56" / "−$12.00" as text. */
  function moneyText(cents) {
    const n = Number(cents) || 0;
    return (n < 0 ? "−$" : "$") + number.format(Math.abs(n) / 100);
  }

  /** moneyText in a span with class "amount" (+ "neg" when negative). */
  function money(cents) {
    const n = Number(cents) || 0;
    return el("span", { class: n < 0 ? "amount neg" : "amount" }, moneyText(n));
  }

  /** Parse "12.34" / "-12" / "(5.00)" into integer cents, or null. */
  function parseMoney(text) {
    let s = String(text ?? "").trim().replace(/[$,\s]/g, "");
    if (!s) return null;
    let neg = false;
    if (/^\(.*\)$/.test(s)) {
      neg = true;
      s = s.slice(1, -1);
    }
    if (s.startsWith("-") || s.startsWith("−")) {
      neg = !neg;
      s = s.slice(1);
    }
    if (!/^\d*(\.\d{0,2})?$/.test(s) || s === "" || s === ".") return null;
    const [w, f = ""] = s.split(".");
    const cents = Number(w || "0") * 100 + Number((f + "00").slice(0, 2));
    return neg ? -cents : cents;
  }

  /** A value safe to put in SQL as a number; throws otherwise. */
  function sqlNumber(v) {
    const n = Number(v);
    if (!Number.isFinite(n)) throw new Error(`not a number: ${v}`);
    return String(n);
  }

  window.nestegg = Object.freeze({
    ready,
    query: (sql) => call("query", { sql }),
    action: (name, args = {}) => call("action", { name, args }),
    command: (command, args = {}) => call("command", { command, args }),
    importFile: (opts) => call("import", opts),
    state: Object.freeze({
      get: (key) => state[key],
      set: (key, value) => call("setState", { key, value }),
      on: (key, fn) => {
        if (!stateListeners.has(key)) stateListeners.set(key, []);
        stateListeners.get(key).push(fn);
      },
    }),
    onData: (fn) => dataListeners.push(fn),
    toast: (message, kind = "info") => call("toast", { message, kind }),
    el,
    svg,
    money,
    moneyText,
    parseMoney,
    sqlNumber,
  });
})();
