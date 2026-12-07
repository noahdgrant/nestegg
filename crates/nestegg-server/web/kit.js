// Nestegg UI kit for plugin pages. Load it before your own script:
//   <link rel="stylesheet" href="/kit/kit.css">
//   <script src="/kit/kit.js"></script>
//
// Plugin pages run sandboxed with no network access. Everything goes through
// `nestegg`, which asks the shell, which asks the server with this plugin's
// permissions:
//   await nestegg.ready
//   nestegg.query(sql)                 rows from v_* / published / i_* views
//   nestegg.action(name, args)         actions listed in the manifest
//   nestegg.command(name, args)        this plugin's own main.js commands
//   nestegg.importFile({account_id, file_name, text, mapping?, parser?})
//                                      needs "import.rows" permission
//   nestegg.state.get/set/on(key)      state shared by every region on the
//                                      page, e.g. the selected account_id
//   nestegg.onData(fn)                 called after any change to the book
//   nestegg.toast(message, kind?)
// Helpers: nestegg.el(tag, props, ...children), nestegg.svg(...) for SVG,
//          nestegg.money(cents, currency?) (a span), nestegg.moneyText(cents, currency?),
//          nestegg.currency() (the book's currency code),
//          nestegg.decimals(currency?) (2 for CAD, 0 for JPY, 3 for KWD),
//          nestegg.amountText(cents, currency?) ("1234.50", for inputs),
//          nestegg.units(cents, currency?) (whole units, for charts),
//          nestegg.parseMoney(text, currency?), nestegg.sqlNumber(value),
// Amounts (`*_cents`) are whole numbers of a currency's smallest unit: cents
// for most, yen for JPY. These helpers take the currency (the book's if left
// out), so never divide by 100 yourself.
//          nestegg.accountLabels(accounts) (short unique names from paths)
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
    } else if (m.type === "act") {
      // A scripted step from `nestegg screenshot`, sent by the shell.
      let reply;
      try {
        reply = { ok: act(m.step) };
      } catch (e) {
        reply = { error: e.message };
      }
      parent.postMessage({ nestegg: 1, actReply: m.actId, ...reply }, "*");
      setTimeout(reportSize, 200);
    }
  });

  const visible = (node) => {
    const r = node.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  };
  const ownText = (node) => (node.textContent || "").replace(/\s+/g, " ").trim();

  /** Elements matching {selector} or {text} (visible text, exact, innermost). */
  function find(target) {
    if (typeof target === "string") target = { text: target };
    if (target.selector) return [...document.querySelectorAll(target.selector)].filter(visible);
    const text = String(target.text ?? "").replace(/\s+/g, " ").trim();
    const hits = [...document.body.querySelectorAll("*")].filter(
      (n) => ownText(n) === text && visible(n) && ![...n.children].some((c) => ownText(c) === text),
    );
    if (hits.length) return hits;
    // Form fields by label, placeholder or aria-label; other elements (icon
    // buttons) by aria-label or title.
    return [...document.body.querySelectorAll("*")].filter(
      (n) =>
        visible(n) &&
        (n.getAttribute("aria-label") === text ||
          (n.matches("input, select, textarea") &&
            (n.placeholder === text || [...(n.labels || [])].some((l) => ownText(l) === text))) ||
          (n.matches("button, a, [role=button]") && n.title === text)),
    );
  }

  const of = (hits) => (hits.length > 1 ? ` (first of ${hits.length} matches)` : "");

  function act(step) {
    if (step.probe) {
      // How many elements the step would match here, without acting.
      const target = step.click ?? step.fill;
      const t = typeof target === "object" ? { ...target } : target;
      if (typeof t === "object") delete t.value;
      return String(find(t).length);
    }
    if (step.click !== undefined) {
      const hits = find(step.click);
      const [node] = hits;
      if (!node) throw new Error(`nothing to click matching ${JSON.stringify(step.click)}`);
      for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) {
        node.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, view: window }));
      }
      return `clicked <${node.tagName.toLowerCase()}>${of(hits)}`;
    }
    if (step.fill !== undefined) {
      const target = { ...step.fill };
      const value = String(target.value ?? "");
      delete target.value;
      const hits = find(target);
      let [node] = hits;
      if (node && !/^(INPUT|SELECT|TEXTAREA)$/.test(node.tagName)) {
        node = node.querySelector("input, select, textarea") ||
          (node.htmlFor && document.getElementById(node.htmlFor));
      }
      if (!node) throw new Error(`no field matching ${JSON.stringify(step.fill)}`);
      const proto = Object.getPrototypeOf(node);
      Object.getOwnPropertyDescriptor(proto, "value").set.call(node, value);
      node.dispatchEvent(new Event("input", { bubbles: true }));
      node.dispatchEvent(new Event("change", { bubbles: true }));
      return `filled <${node.tagName.toLowerCase()}>${of(hits)}`;
    }
    throw new Error(`unknown step ${JSON.stringify(step)}`);
  }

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
  function reportSize() {
    call("size", {
      content: document.documentElement.scrollHeight,
      frame: window.innerHeight,
    }).catch(() => {});
  }
  window.addEventListener("load", () => {
    setTimeout(reportSize, 300);
    setTimeout(reportSize, 1000);
  });
  window.addEventListener("resize", () => setTimeout(reportSize, 200));

  let bookCurrency = "USD";
  /** Currencies whose smallest unit isn't a hundredth: code -> decimals. */
  const decimalsOf = new Map();
  const ready = call("hello")
    .then((r) => {
      state = r?.state || {};
      return call("query", {
        sql: "SELECT currency, decimals, 1 AS book FROM v_book UNION ALL SELECT code, decimals, 0 FROM v_currencies",
      });
    })
    .then((rows) => {
      for (const r of rows || []) {
        if (r.book) bookCurrency = r.currency;
        else decimalsOf.set(r.currency, r.decimals);
      }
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

  /** Digits after the point: 2 for most currencies, 0 for JPY, 3 for KWD. */
  function decimals(currency = bookCurrency) {
    return decimalsOf.get(currency || bookCurrency) ?? 2;
  }

  const formats = new Map();
  function number(d) {
    if (!formats.has(d)) {
      formats.set(d, new Intl.NumberFormat(undefined, { minimumFractionDigits: d, maximumFractionDigits: d }));
    }
    return formats.get(d);
  }

  /** An amount in whole units: 1234.5 for 123450 cents, 1500 for 1500 yen. */
  function units(cents, currency) {
    return (Number(cents) || 0) / 10 ** decimals(currency);
  }

  /** An amount as plain text for an input: "-1234.50", "1500" for yen. */
  function amountText(cents, currency) {
    return units(cents, currency).toFixed(decimals(currency));
  }

  const symbols = new Map();
  /** The book's currency as its symbol ("$", "€"); others by code ("USD "). */
  function prefix(currency) {
    if (currency !== bookCurrency) return `${currency} `;
    if (!symbols.has(currency)) {
      let sym = "$";
      try {
        sym = new Intl.NumberFormat(undefined, { style: "currency", currency, currencyDisplay: "narrowSymbol" })
          .formatToParts(0)
          .find((p) => p.type === "currency").value;
      } catch {}
      symbols.set(currency, sym);
    }
    return symbols.get(currency);
  }

  /** "$1,234.56" / "−$12.00" as text; another currency than the book's by
   * code: "USD 1,234.56", "JPY 1,500". */
  function moneyText(cents, currency = bookCurrency) {
    const n = Number(cents) || 0;
    const c = currency || bookCurrency;
    return (n < 0 ? "−" : "") + prefix(c) + number(decimals(c)).format(Math.abs(units(n, c)));
  }

  /** moneyText in a span with class "amount" (+ "neg" when negative). */
  function money(cents, currency) {
    const n = Number(cents) || 0;
    return el("span", { class: n < 0 ? "amount neg" : "amount" }, moneyText(n, currency));
  }

  /** Parse "12.34" / "-12" / "(5.00)" into integer cents (or the currency's
   * smallest unit: "1500" yen is 1500), or null. */
  function parseMoney(text, currency) {
    const d = decimals(currency);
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
    if (!new RegExp(`^\\d*(\\.\\d{0,${d}})?$`).test(s) || s === "" || s === ".") return null;
    const [w, f = ""] = s.split(".");
    const cents = Number(w || "0") * 10 ** d + Number((f + "0".repeat(d)).slice(0, d) || "0");
    return neg ? -cents : cents;
  }

  /** A value safe to put in SQL as a number; throws otherwise. */
  function sqlNumber(v) {
    const n = Number(v);
    if (!Number.isFinite(n)) throw new Error(`not a number: ${v}`);
    return String(n);
  }

  /**
   * Short labels that still tell accounts apart: each account's name, or as
   * much of its path as makes it unique ("Interest › Chequing"). Takes rows
   * with `id` and `path` (from v_accounts); returns a Map id -> label.
   */
  function accountLabels(accounts) {
    const parts = new Map(accounts.map((a) => [a.id, String(a.path ?? a.name).split(":")]));
    const tail = (id, n) => parts.get(id).slice(-n).join(":");
    const labels = new Map();
    for (const a of accounts) {
      const p = parts.get(a.id);
      let n = 1;
      while (n < p.length && accounts.some((b) => b.id !== a.id && tail(b.id, n) === tail(a.id, n))) n++;
      labels.set(a.id, p.slice(-n).join(" › "));
    }
    return labels;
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
    amountText,
    units,
    decimals,
    sqlNumber,
    accountLabels,
    /** The book's currency code, e.g. "CAD" (after `ready`). */
    currency: () => bookCurrency,
  });
})();
