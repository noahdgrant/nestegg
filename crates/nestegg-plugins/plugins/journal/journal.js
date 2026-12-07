// Journal: every transaction with all its postings, newest first, filtered by
// account, month or text, and an editor for a transaction's postings (the
// detailed form of transaction.create / transaction.update).
"use strict";
const { el, money, moneyText, parseMoney, amountText, sqlNumber } = nestegg;

const PAGE = 50; // transactions per load; "Show more" adds another page
const filters = { q: "", account: "", month: "" };
let limit = PAGE;
let draft = null; // the transaction being edited: { id?, date, payee, memo, rows }

const KINDS = [
  ["asset", "Assets"],
  ["liability", "Liabilities"],
  ["income", "Income"],
  ["expense", "Expenses"],
  ["equity", "Equity"],
];

const sqlText = (s) => `'${String(s).replace(/'/g, "''")}'`;
const today = () => new Date().toLocaleDateString("en-CA");

async function load() {
  const book = nestegg.currency();
  const accounts = await nestegg.query(
    "SELECT id, name, kind, path, currency, archived FROM v_accounts ORDER BY path",
  );
  const where = [];
  if (filters.account) {
    where.push(`p.transaction_id IN (SELECT transaction_id FROM v_postings WHERE account_id = ${sqlNumber(filters.account)})`);
  }
  if (/^\d{4}-\d{2}$/.test(filters.month)) where.push(`substr(p.date, 1, 7) = ${sqlText(filters.month)}`);
  if (filters.q.trim()) {
    const like = sqlText(`%${filters.q.trim()}%`);
    where.push(`(p.payee LIKE ${like} OR p.transaction_memo LIKE ${like} OR p.memo LIKE ${like} OR p.account_name LIKE ${like})`);
  }
  const ids = await nestegg.query(
    `SELECT p.transaction_id, MAX(p.date) AS date FROM v_postings p
     ${where.length ? `WHERE ${where.join(" AND ")}` : ""}
     GROUP BY p.transaction_id ORDER BY date DESC, p.transaction_id DESC LIMIT ${limit + 1}`,
  );
  const more = ids.length > limit;
  const shown = ids.slice(0, limit).map((r) => r.transaction_id);
  let postings = [];
  let imported = new Set();
  if (shown.length) {
    const list = shown.map(sqlNumber).join(",");
    postings = await nestegg.query(
      `SELECT posting_id, transaction_id, date, payee, transaction_memo, account_id, amount_cents, value_cents,
              currency, memo, cleared
       FROM v_postings WHERE transaction_id IN (${list}) ORDER BY posting_id`,
    );
    const rows = await nestegg.query(
      `SELECT DISTINCT transaction_id FROM v_transactions WHERE import_row_id IS NOT NULL AND transaction_id IN (${list})`,
    );
    imported = new Set(rows.map((r) => r.transaction_id));
  }
  const byId = new Map(shown.map((id) => [id, null]));
  for (const p of postings) {
    if (!byId.get(p.transaction_id)) {
      byId.set(p.transaction_id, { id: p.transaction_id, date: p.date, payee: p.payee, memo: p.transaction_memo, postings: [] });
    }
    byId.get(p.transaction_id).postings.push(p);
  }
  return { book, accounts, txns: [...byId.values()].filter(Boolean), imported, more };
}

// ---- editor ----------------------------------------------------------------

function emptyRow() {
  return { account_id: "", amount: "", value: "", memo: "", cleared: false };
}

function draftFrom(t, book) {
  return {
    id: t.id,
    date: t.date,
    payee: t.payee ?? "",
    memo: t.memo ?? "",
    rows: t.postings.map((p) => ({
      account_id: String(p.account_id),
      amount: amountText(p.amount_cents, p.currency),
      value: p.currency !== book ? amountText(p.value_cents, book) : "",
      memo: p.memo ?? "",
      cleared: !!p.cleared,
    })),
  };
}

/** The rows' total in the book's currency, or why it isn't known yet. */
function balanceOf(data, rows) {
  const currencyOf = (id) => data.accounts.find((a) => String(a.id) === String(id))?.currency;
  let sum = 0;
  const unvalued = new Set();
  for (const r of rows) {
    if (r.amount.trim() === "") continue;
    // A row without an account yet counts in the book's currency.
    const cur = r.account_id ? currencyOf(r.account_id) : data.book;
    const amount = parseMoney(r.amount, cur);
    if (amount === null) return { error: `"${r.amount}" isn't an amount` };
    if (cur === data.book) sum += amount;
    else if (r.value.trim() !== "") {
      const v = parseMoney(r.value, data.book);
      if (v === null) return { error: `"${r.value}" isn't an amount` };
      sum += v;
    } else unvalued.add(cur);
  }
  return { sum, unvalued: [...unvalued] };
}

function accountSelect(data, labels, row, onchange) {
  const options = KINDS.map(([kind, label]) =>
    el("optgroup", { label },
      data.accounts
        .filter((a) => a.kind === kind && (!a.archived || String(a.id) === row.account_id))
        .map((a) => el("option", { value: String(a.id), selected: String(a.id) === row.account_id },
          labels.get(a.id) + (a.currency !== data.book ? ` (${a.currency})` : "")))));
  return el("select", { "aria-label": "Account", onchange },
    el("option", { value: "", selected: !row.account_id }, "Pick an account…"), options);
}

function editor(data) {
  const labels = nestegg.accountLabels(data.accounts);
  const card = el("div", { class: "card stack editor" });
  const currencyOf = (id) => data.accounts.find((a) => String(a.id) === String(id))?.currency;

  const balanceLine = el("div", { class: "balance-line" });
  const balanceBtn = el("button", { class: "btn small", onclick: () => fillBalance() }, "Balance");
  const refreshBalance = () => {
    const b = balanceOf(data, draft.rows);
    balanceBtn.hidden = true;
    if (!draft.rows.some((r) => r.amount.trim() !== "")) {
      balanceLine.className = "balance-line ok";
      balanceLine.textContent = "";
    } else if (b.error) {
      balanceLine.className = "balance-line off";
      balanceLine.textContent = b.error;
    } else if (b.unvalued.length) {
      balanceLine.className = "balance-line ok";
      balanceLine.textContent = `${b.unvalued.join(", ")} postings without a value get one from the other postings or the exchange rate when you save.`;
    } else if (b.sum !== 0) {
      balanceLine.className = "balance-line off";
      balanceLine.textContent = `Unbalanced by ${moneyText(b.sum)}: postings must add up to zero.`;
      balanceBtn.hidden = false;
    } else {
      const unpicked = draft.rows.some((r) => !r.account_id && r.amount.trim() !== "");
      balanceLine.className = unpicked ? "balance-line off" : "balance-line ok";
      balanceLine.textContent = unpicked ? "Balanced. Pick an account for the new posting." : "Balanced.";
    }
  };
  const rebuild = () => card.replaceWith(editor(data));

  function fillBalance() {
    const b = balanceOf(data, draft.rows);
    if (b.error || b.unvalued.length || !b.sum) return;
    const blank = draft.rows.find((r) => r.amount.trim() === "" && (!r.account_id || currencyOf(r.account_id) === data.book));
    const text = amountText(-b.sum);
    if (blank) blank.amount = text;
    else draft.rows.push({ ...emptyRow(), amount: text });
    rebuild();
  }

  const date = el("input", { type: "date", "aria-label": "Date", value: draft.date, oninput: (e) => (draft.date = e.target.value) });
  const payee = el("input", { "aria-label": "Description", placeholder: "Description", value: draft.payee, oninput: (e) => (draft.payee = e.target.value) });
  const memo = el("input", { "aria-label": "Notes", placeholder: "Notes (optional)", value: draft.memo, oninput: (e) => (draft.memo = e.target.value) });

  const rows = draft.rows.map((r, i) => {
    const cur = currencyOf(r.account_id);
    const foreign = cur && cur !== data.book;
    return el("tr", {},
      el("td", {}, accountSelect(data, labels, r, (e) => ((r.account_id = e.target.value), rebuild()))),
      el("td", { class: "num" },
        el("input", { class: "amt", "aria-label": `Amount ${i + 1}`, inputmode: "decimal", placeholder: "0.00", value: r.amount,
          oninput: (e) => ((r.amount = e.target.value), refreshBalance()) }),
        cur ? el("span", { class: "cur" }, cur) : null),
      el("td", { class: "num" }, foreign
        ? [el("input", { class: "amt", "aria-label": `Value ${i + 1} in ${data.book}`, inputmode: "decimal", placeholder: "auto", value: r.value,
            title: `What it was worth in ${data.book}. Leave blank to work it out.`,
            oninput: (e) => ((r.value = e.target.value), refreshBalance()) }), el("span", { class: "cur" }, data.book)]
        : null),
      el("td", {}, el("input", { class: "memo-in", "aria-label": `Memo ${i + 1}`, placeholder: "Memo", value: r.memo, oninput: (e) => (r.memo = e.target.value) })),
      el("td", {}, el("input", { type: "checkbox", "aria-label": `Cleared ${i + 1}`, title: "Cleared", checked: r.cleared, onchange: (e) => (r.cleared = e.target.checked) })),
      el("td", {}, el("button", { class: "btn ghost small", title: "Remove this posting", "aria-label": `Remove posting ${i + 1}`,
        onclick: () => (draft.rows.splice(i, 1), rebuild()) }, "✕")));
  });

  const save = async () => {
    const filled = draft.rows.filter((r) => r.account_id || r.amount.trim() !== "");
    if (!draft.date) return nestegg.toast("Pick a date", "error");
    if (filled.length < 2) return nestegg.toast("A transaction needs at least two postings", "error");
    const postings = [];
    for (const r of filled) {
      if (!r.account_id) return nestegg.toast("Pick an account for every posting", "error");
      const cur = currencyOf(r.account_id);
      const amount = parseMoney(r.amount, cur);
      if (amount === null) return nestegg.toast(`Amount: "${r.amount}" isn't an amount in ${cur}`, "error");
      const p = { account_id: Number(r.account_id), amount_cents: amount, memo: r.memo.trim() || null, cleared: r.cleared };
      if (cur !== data.book && r.value.trim() !== "") {
        const v = parseMoney(r.value, data.book);
        if (v === null) return nestegg.toast(`Value: "${r.value}" isn't an amount in ${data.book}`, "error");
        p.value_cents = v;
      }
      postings.push(p);
    }
    const args = { date: draft.date, payee: draft.payee.trim(), memo: draft.memo.trim() || null, postings };
    try {
      if (draft.id) await nestegg.action("transaction.update", { id: draft.id, ...args });
      else await nestegg.action("transaction.create", args);
      nestegg.toast(draft.id ? "Saved" : "Added the transaction");
      draft = null;
      render();
    } catch (e) {
      nestegg.toast(e.message, "error");
    }
  };
  const remove = async () => {
    if (!confirm(`Delete "${draft.payee || "this transaction"}"? Undo brings it back.`)) return;
    try {
      await nestegg.action("transaction.delete", { id: draft.id });
      nestegg.toast("Deleted the transaction");
      draft = null;
      render();
    } catch (e) {
      nestegg.toast(e.message, "error");
    }
  };

  card.append(
    el("h3", {}, draft.id ? "Edit transaction" : "New transaction"),
    el("div", { class: "fields" },
      el("label", {}, "Date", date),
      el("label", {}, "Description", payee),
      el("label", {}, "Notes", memo)),
    el("div", { class: "scroll-x" },
      el("table", { class: "data splits" },
        el("thead", {}, el("tr", {},
          el("th", {}, "Account"),
          el("th", { class: "num", title: "Positive adds to an asset or expense account; negative to income, a liability or equity, or takes money out of an asset." }, "Amount"),
          el("th", { class: "num" }, `Value in ${data.book}`),
          el("th", {}, "Memo"),
          el("th", { title: "Cleared" }, "✓"),
          el("th", {}))),
        el("tbody", {}, rows))),
    el("div", { class: "row" },
      el("button", { class: "btn small", onclick: () => (draft.rows.push(emptyRow()), rebuild()) }, "Add posting"),
      balanceLine, balanceBtn),
    el("p", { class: "muted", style: "font-size:13px;margin:0" },
      "Amounts are in each account's currency. Money into an asset or an expense is positive; money out of an asset, and income, are negative. They add up to zero."),
    el("div", { class: "row" },
      el("button", { class: "btn primary", onclick: save }, draft.id ? "Save" : "Add transaction"),
      el("button", { class: "btn ghost", onclick: () => ((draft = null), render()) }, "Cancel"),
      el("span", { class: "spacer" }),
      draft.id ? el("button", { class: "btn ghost", onclick: remove }, "Delete transaction") : null));
  refreshBalance();
  return card;
}

// ---- list ------------------------------------------------------------------

function txnBody(data, labels, t) {
  const head = el("tr", { class: "head" },
    el("td", {}, t.date),
    el("td", { class: "payee" }, t.payee || el("span", { class: "muted" }, "(no description)"),
      data.imported.has(t.id) ? el("span", { class: "badge", title: "Created by importing a file" }, "imported") : null),
    el("td", { class: "memo", title: t.memo ?? "" }, t.memo ?? ""),
    el("td", {}), el("td", {}),
    el("td", { class: "num" }, el("button", {
      class: "btn ghost small",
      "aria-label": `Edit ${t.payee || "transaction"} of ${t.date}`,
      onclick: () => {
        draft = draftFrom(t, data.book);
        render();
        window.scrollTo(0, 0);
      },
    }, "Edit")));
  const lines = t.postings.map((p) => el("tr", { class: "posting" },
    el("td", {}),
    el("td", { class: "acct" }, labels.get(p.account_id) ?? `#${p.account_id}`),
    el("td", { class: "memo", title: p.memo ?? "" }, p.memo ?? ""),
    el("td", { class: "num" }, money(p.amount_cents, p.currency)),
    el("td", { class: "num muted" }, p.currency !== data.book ? moneyText(p.value_cents) : ""),
    el("td", { class: "num muted", title: p.cleared ? "Cleared" : "" }, p.cleared ? "✓" : "")));
  return el("tbody", { class: "txn" }, head, lines);
}

function filterBar(data, labels) {
  const q = el("input", { type: "search", "aria-label": "Search", placeholder: "Search description, memo, account", value: filters.q });
  let timer = null;
  q.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      filters.q = q.value;
      limit = PAGE;
      render();
    }, 250);
  });
  const account = el("select", {
    "aria-label": "Account filter",
    onchange: (e) => ((filters.account = e.target.value), (limit = PAGE), render()),
  },
  el("option", { value: "" }, "All accounts"),
  KINDS.map(([kind, label]) => el("optgroup", { label },
    data.accounts.filter((a) => a.kind === kind && !a.archived)
      .map((a) => el("option", { value: String(a.id), selected: String(a.id) === filters.account }, labels.get(a.id))))));
  const month = el("input", {
    type: "month",
    "aria-label": "Month filter",
    value: filters.month,
    onchange: (e) => ((filters.month = e.target.value), (limit = PAGE), render()),
  });
  const clear = filters.q || filters.account || filters.month
    ? el("button", { class: "btn ghost small", onclick: () => (Object.assign(filters, { q: "", account: "", month: "" }), (limit = PAGE), render()) }, "Clear filters")
    : null;
  return el("div", { class: "filters" }, q, account, month, clear,
    el("span", { class: "spacer" }),
    el("button", {
      class: "btn primary",
      onclick: () => {
        draft = { date: today(), payee: "", memo: "", rows: [emptyRow(), emptyRow()] };
        render();
        window.scrollTo(0, 0);
      },
    }, "New transaction"));
}

async function render() {
  const app = document.getElementById("app");
  let data;
  try {
    data = await load();
  } catch (e) {
    app.replaceChildren(el("div", { class: "card" }, `Couldn't load transactions: ${e.message}`));
    return;
  }
  // Keep the search box's focus and caret across the re-render.
  const focused = document.activeElement?.getAttribute("aria-label");
  const labels = nestegg.accountLabels(data.accounts);
  const list = data.txns.length
    ? el("div", { class: "scroll-x" },
        el("table", { class: "data journal" },
          el("thead", {}, el("tr", {},
            el("th", {}, "Date"),
            el("th", {}, "Description / account"),
            el("th", {}, "Memo"),
            el("th", { class: "num" }, "Amount"),
            el("th", { class: "num" }, `Value in ${data.book}`),
            el("th", {}))),
          data.txns.map((t) => txnBody(data, labels, t))))
    : el("div", { class: "empty" }, filters.q || filters.account || filters.month ? "No transactions match." : "No transactions yet.");
  app.replaceChildren(...[
    el("h2", {}, "Journal"),
    el("p", { class: "muted", style: "margin:0" }, "Every transaction with all its postings. Edit one to split it across categories or change any side of it."),
    draft ? editor(data) : null,
    filterBar(data, labels),
    list,
    data.more ? el("button", { class: "btn", onclick: () => ((limit += PAGE), render()) }, "Show more") : null,
  ].filter(Boolean));
  if (focused === "Search") {
    const q = app.querySelector('input[aria-label="Search"]');
    q.focus();
    q.setSelectionRange(q.value.length, q.value.length);
  }
}

nestegg.ready.then(render);
nestegg.onData(() => render());
