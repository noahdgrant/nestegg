// Register: the selected account's transactions, newest first, with a
// running balance. Change a category inline, delete, or add one by hand.
"use strict";
const { el, money, sqlNumber } = nestegg;
let filter = "";

/** Options for a category picker: categories, then other accounts as transfers. */
function categoryOptions(accounts, accountId, selectedId) {
  const labels = nestegg.accountLabels(accounts);
  const group = (label, kinds) =>
    el(
      "optgroup",
      { label },
      accounts
        .filter((a) => kinds.includes(a.kind) && a.id !== accountId)
        .map((a) => el("option", { value: a.id, selected: a.id === selectedId }, labels.get(a.id))),
    );
  return [
    group("Spending", ["expense"]),
    group("Income", ["income"]),
    group("Transfer to/from", ["asset", "liability"]),
  ];
}

async function render() {
  const app = document.getElementById("app");
  const accountId = nestegg.state.get("account_id");
  if (accountId === undefined || accountId === null) {
    app.replaceChildren(el("div", { class: "empty" }, "Pick an account on the left, or add one there."));
    return;
  }
  const id = sqlNumber(accountId);
  const [account] = await nestegg.query(
    `SELECT account_id, account_name, kind, balance_cents, currency FROM v_balances WHERE account_id = ${id}`,
  );
  if (!account) {
    app.replaceChildren(el("div", { class: "empty" }, "That account no longer exists."));
    return;
  }
  const accounts = await nestegg.query(
    "SELECT id, name, kind, system_key, path, currency FROM v_accounts WHERE archived = 0 ORDER BY path",
  );
  const txns = await nestegg.query(
    `SELECT transaction_id, date, payee, memo, amount_cents, category_id, category_name
     FROM v_transactions WHERE account_id = ${id}
     ORDER BY date, transaction_id`,
  );

  // Running balance, oldest to newest, then show newest first.
  let running = 0;
  for (const t of txns) {
    running += t.amount_cents;
    t.balance = running;
  }
  txns.reverse();
  const shown = filter
    ? txns.filter((t) => `${t.payee} ${t.category_name} ${t.memo ?? ""}`.toLowerCase().includes(filter))
    : txns;

  const search = el("input", {
    type: "search",
    placeholder: "Filter",
    value: filter,
    "aria-label": "Filter transactions",
    oninput: (e) => {
      filter = e.target.value.trim().toLowerCase();
      render();
    },
  });

  const header = el(
    "div",
    { class: "row" },
    el("h2", {}, account.account_name),
    money(account.kind === "liability" ? -account.balance_cents : account.balance_cents, account.currency),
    el("span", { class: "spacer" }),
    search,
  );

  const rows = shown.map((t) =>
    el(
      "tr",
      {},
      el("td", { class: "muted" }, t.date),
      el("td", {}, t.payee || el("span", { class: "muted" }, "(no payee)")),
      el("td", {}, categoryCell(t, accounts, account.account_id)),
      el("td", { class: "num" }, money(t.amount_cents, account.currency)),
      el("td", { class: "num muted" }, money(t.balance, account.currency)),
      el(
        "td",
        {},
        el("button", {
          class: "btn ghost small",
          title: "Delete",
          "aria-label": `Delete ${t.payee}`,
          text: "×",
          onclick: async () => {
            if (!confirm(`Delete "${t.payee}" on ${t.date}? You can undo this.`)) return;
            try {
              await nestegg.action("transaction.delete", { id: t.transaction_id });
            } catch (e) {
              nestegg.toast(e.message, "error");
            }
          },
        }),
      ),
    ),
  );

  const table = el(
    "table",
    { class: "data" },
    el(
      "thead",
      {},
      el(
        "tr",
        {},
        el("th", {}, "Date"),
        el("th", {}, "Payee"),
        el("th", {}, "Category"),
        el("th", { class: "num" }, "Amount"),
        el("th", { class: "num" }, "Balance"),
        el("th", {}),
      ),
    ),
    el("tbody", {}, entryRow(accounts, account.account_id), rows),
  );
  const active = document.activeElement === document.querySelector('input[type="search"]');
  app.replaceChildren(header, table, txns.length ? "" : el("div", { class: "empty" }, "No transactions yet."));
  if (active) {
    const s = app.querySelector('input[type="search"]');
    s.focus();
    s.setSelectionRange(s.value.length, s.value.length);
  }
}

function categoryCell(t, accounts, accountId) {
  if (t.category_id === null) return el("span", { class: "muted" }, "Split");
  return el(
    "select",
    {
      "aria-label": `Category for ${t.payee}`,
      onchange: async (e) => {
        try {
          await nestegg.action("transaction.set_category", {
            id: t.transaction_id,
            category_id: Number(e.target.value),
          });
        } catch (err) {
          nestegg.toast(err.message, "error");
          render();
        }
      },
    },
    categoryOptions(accounts, accountId, t.category_id),
  );
}

/** First table row: add a transaction by hand. */
function entryRow(accounts, accountId) {
  const today = new Date().toISOString().slice(0, 10);
  const date = el("input", { type: "date", value: today, "aria-label": "Date" });
  const payee = el("input", { placeholder: "New transaction", "aria-label": "Payee" });
  const unc = accounts.find((a) => a.system_key === "uncategorized");
  const category = el("select", { "aria-label": "Category" }, categoryOptions(accounts, accountId, unc?.id));
  const amount = el("input", { placeholder: "-12.34", size: 9, "aria-label": "Amount", inputmode: "decimal" });
  const add = async () => {
    const currency = accounts.find((a) => a.id === accountId)?.currency;
    const cents = nestegg.parseMoney(amount.value, currency);
    if (cents === null || cents === 0) {
      nestegg.toast("Enter an amount, negative for money out", "error");
      amount.focus();
      return;
    }
    try {
      await nestegg.action("transaction.create", {
        date: date.value,
        payee: payee.value,
        account_id: accountId,
        amount_cents: cents,
        category_id: Number(category.value),
      });
    } catch (e) {
      nestegg.toast(e.message, "error");
    }
  };
  amount.addEventListener("keydown", (e) => e.key === "Enter" && add());
  return el(
    "tr",
    {},
    el("td", {}, date),
    el("td", {}, payee),
    el("td", {}, category),
    el("td", { class: "num" }, amount),
    el("td", {}),
    el("td", {}, el("button", { class: "btn small", onclick: add }, "Add")),
  );
}

nestegg.ready.then(render);
nestegg.onData(render);
nestegg.state.on("account_id", () => {
  filter = "";
  render();
});
