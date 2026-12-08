// Accounts sidebar: balances by group; clicking an account selects it for
// every region on the page (state "account_id").
"use strict";
const { el, money, moneyText } = nestegg;

// Show balances the way people think of them: what you have, what you owe,
// what came in, what went out.
const GROUPS = [
  { kind: "asset", title: "Accounts", sign: 1 },
  { kind: "liability", title: "Owed", sign: -1 },
  { kind: "income", title: "Income", sign: -1, collapsed: true },
  { kind: "expense", title: "Spending", sign: 1, collapsed: true },
];

// Folders (accounts with sub-accounts) show their subtree's total and fold
// open and shut; what's folded is remembered in this browser.
const FOLDED_KEY = "nestegg.sidebar.folded";
let folded = new Set();
try {
  folded = new Set(JSON.parse(localStorage.getItem(FOLDED_KEY) || "[]"));
} catch {}
let showUnused = false;
// The add form is shut until asked for; `adding` is the kind it opens with.
let adding = null;
function startAdding(kind) {
  adding = kind;
  render();
}

function toggleFold(id) {
  folded.has(id) ? folded.delete(id) : folded.add(id);
  try {
    localStorage.setItem(FOLDED_KEY, JSON.stringify([...folded]));
  } catch {}
  render();
}

/** Accounts of one kind as a tree, with subtree totals and posting counts. */
function tree(rows) {
  const byId = new Map(rows.map((r) => [r.account_id, { ...r, children: [] }]));
  const roots = [];
  for (const n of byId.values()) {
    const parent = byId.get(n.parent_id);
    (parent ? parent.children : roots).push(n);
  }
  const sum = (n) => {
    n.children.sort((a, b) => a.account_name.localeCompare(b.account_name));
    for (const c of n.children) sum(c);
    // Totals are in the book's currency; an account in another currency counts
    // at the latest rate (book_cents), or not at all when no rate is known.
    n.total = (n.book_cents ?? 0) + n.children.reduce((s, c) => s + c.total, 0);
    n.unpriced = (n.book_cents === null ? 1 : 0) + n.children.reduce((s, c) => s + c.unpriced, 0);
    n.used = n.postings + n.children.reduce((s, c) => s + c.used, 0);
  };
  roots.forEach(sum);
  roots.sort((a, b) => a.account_name.localeCompare(b.account_name));
  // A single top folder with nothing of its own ("Assets" holding every
  // account) repeats the section heading: show its children instead. Built-in
  // accounts (Uncategorized) stay at the end and don't count.
  const builtIn = roots.filter((n) => n.system_key);
  let top = roots.filter((n) => !n.system_key);
  while (top.length === 1 && top[0].children.length && top[0].postings === 0) top = top[0].children;
  return [...top, ...builtIn];
}

async function render() {
  const rows = await nestegg.query(`
    SELECT b.account_id, b.account_name, b.kind, b.balance_cents, b.currency, b.book_cents,
           a.parent_id, a.system_key,
           (SELECT COUNT(*) FROM v_postings p WHERE p.account_id = b.account_id) AS postings
    FROM v_balances b JOIN v_accounts a ON a.id = b.account_id
    WHERE b.archived = 0`);
  const selected = nestegg.state.get("account_id");
  let unused = 0;
  const sections = GROUPS.map((g) => {
    const items = rows.filter((r) => r.kind === g.kind);
    if (items.length === 0 && g.collapsed) return null;
    const total = items.reduce((s, r) => s + (r.book_cents ?? 0), 0) * g.sign;
    const unpriced = items.filter((r) => r.book_cents === null).map((r) => r.account_name);
    const selectable = g.kind === "asset" || g.kind === "liability";
    // Income and spending categories never used are hidden unless asked for;
    // bank accounts always show, so a new one appears as soon as it's added.
    const hideUnused = !selectable && !showUnused;
    const lines = [];
    const walk = (n, depth) => {
      if (hideUnused && n.used === 0) {
        unused += 1;
        return;
      }
      const isFolder = n.children.length > 0;
      const open = !folded.has(n.account_id);
      lines.push(
        el(
          "li",
          {},
          el(
            "div",
            { class: "tree-row", style: `padding-left:${depth * 12}px` },
            isFolder
              ? el(
                  "button",
                  {
                    class: "fold",
                    "aria-expanded": String(open),
                    "aria-label": `${open ? "Fold" : "Unfold"} ${n.account_name}`,
                    onclick: () => toggleFold(n.account_id),
                  },
                  open ? "▾" : "▸",
                )
              : el("span", { class: "fold" }),
            el(
              "button",
              {
                class: "item",
                "aria-current": String(n.account_id === selected),
                disabled: !selectable && !isFolder,
                onclick: () =>
                  selectable ? nestegg.state.set("account_id", n.account_id) : toggleFold(n.account_id),
              },
              el("span", { class: isFolder ? "folder" : "" }, n.account_name),
              el("span", { class: "spacer" }),
              isFolder
                ? money(n.total * g.sign)
                : el(
                    "span",
                    // Another currency: its own amount, its worth in the book's on hover.
                    n.currency !== nestegg.currency()
                      ? { title: n.book_cents === null ? `No ${n.currency} rate known` : `≈ ${moneyText(n.book_cents * g.sign)}` }
                      : {},
                    money(n.balance_cents * g.sign, n.currency),
                  ),
            ),
          ),
        ),
      );
      if (isFolder && open) n.children.forEach((c) => walk(c, depth + 1));
    };
    tree(items).forEach((n) => walk(n, 0));
    const list = el("ul", { class: "list" }, lines);
    const head = el(
      "div",
      { class: "row" },
      el("h3", {}, g.title),
      el("span", { class: "spacer" }),
      el("span", unpriced.length ? { title: `Leaves out ${unpriced.join(", ")}: no exchange rate known` } : {}, money(total), unpriced.length ? "*" : ""),
    );
    if (g.collapsed) {
      return el("details", { open: openSections.has(g.kind), ontoggle: (e) => remember(g.kind, e.target.open) }, el("summary", {}, head), list);
    }
    if (items.length) return el("section", {}, head, list);
    return el(
      "section",
      {},
      head,
      el(
        "div",
        { class: "row" },
        el("span", { class: "muted" }, "None yet."),
        el("button", { class: "btn small", onclick: () => startAdding(g.kind) }, g.kind === "asset" ? "Add a bank account" : "Add a card or loan"),
      ),
    );
  });
  const more =
    unused || showUnused
      ? el(
          "button",
          { class: "btn ghost small muted", style: "align-self:flex-start", onclick: () => ((showUnused = !showUnused), render()) },
          showUnused ? "Hide unused categories" : `Show ${unused} unused categor${unused === 1 ? "y" : "ies"}`,
        )
      : null;
  document.getElementById("app").replaceChildren(...sections.filter(Boolean), more ?? "", addForm());
}

// Which collapsed sections (Income, Spending) are open survives redraws.
const openSections = new Set();
function remember(kind, open) {
  open ? openSections.add(kind) : openSections.delete(kind);
}

function addForm() {
  if (adding === null) {
    return el("button", { class: "btn", style: "align-self:flex-start", onclick: () => startAdding("asset") }, "+ Add account or category");
  }
  const name = el("input", { placeholder: "Name", required: true, "aria-label": "Account name" });
  const kind = el(
    "select",
    { "aria-label": "Account type" },
    el("option", { value: "asset" }, "Bank account"),
    el("option", { value: "liability" }, "Credit card / loan"),
    el("option", { value: "expense" }, "Spending category"),
    el("option", { value: "income" }, "Income category"),
  );
  kind.value = adding;
  const currency = el("input", {
    "aria-label": "Currency",
    placeholder: nestegg.currency(),
    title: `Leave empty for ${nestegg.currency()}; or a code such as USD`,
    maxlength: 3,
    size: 4,
    style: "width:5em;text-transform:uppercase",
  });
  const form = el(
    "form",
    {
      class: "stack",
      onsubmit: async (e) => {
        e.preventDefault();
        try {
          const code = currency.value.trim().toUpperCase();
          await nestegg.action("account.create", { name: name.value, kind: kind.value, currency: code || null });
          adding = null;
          nestegg.toast(`Added ${name.value}`);
        } catch (err) {
          nestegg.toast(err.message, "error");
        }
      },
    },
    name,
    el(
      "div",
      { class: "row" },
      kind,
      currency,
      el("button", { class: "btn primary", type: "submit" }, "Add"),
      el("button", { class: "btn ghost", type: "button", onclick: () => ((adding = null), render()) }, "Cancel"),
    ),
  );
  setTimeout(() => name.focus());
  return el("section", {}, el("h3", {}, "Add account or category"), form);
}

nestegg.ready.then(render);
nestegg.onData(render);
nestegg.state.on("account_id", render);
