// Accounts sidebar: balances by group; clicking an account selects it for
// every region on the page (state "account_id").
"use strict";
const { el, money } = nestegg;

// Show balances the way people think of them: what you have, what you owe,
// what came in, what went out.
const GROUPS = [
  { kind: "asset", title: "Accounts", sign: 1 },
  { kind: "liability", title: "Owed", sign: -1 },
  { kind: "income", title: "Income", sign: -1, collapsed: true },
  { kind: "expense", title: "Spending", sign: 1, collapsed: true },
];

async function render() {
  const rows = await nestegg.query(
    "SELECT account_id, account_name, kind, balance_cents FROM v_balances WHERE archived = 0 ORDER BY account_name",
  );
  const selected = nestegg.state.get("account_id");
  const sections = GROUPS.map((g) => {
    const items = rows.filter((r) => r.kind === g.kind);
    if (items.length === 0 && g.collapsed) return null;
    const total = items.reduce((s, r) => s + r.balance_cents, 0) * g.sign;
    const list = el(
      "ul",
      { class: "list" },
      items.map((r) => {
        const selectable = g.kind === "asset" || g.kind === "liability";
        return el(
          "li",
          {},
          el(
            "button",
            {
              class: "item",
              "aria-current": String(r.account_id === selected),
              disabled: !selectable,
              onclick: () => nestegg.state.set("account_id", r.account_id),
            },
            el("span", {}, r.account_name),
            el("span", { class: "spacer" }),
            money(r.balance_cents * g.sign),
          ),
        );
      }),
    );
    const head = el("div", { class: "row" }, el("h3", {}, g.title), el("span", { class: "spacer" }), money(total));
    if (g.collapsed) {
      return el("details", {}, el("summary", {}, head), list);
    }
    return el("section", {}, head, items.length ? list : el("p", { class: "muted" }, "None yet."));
  });
  document.getElementById("app").replaceChildren(...sections.filter(Boolean), addForm());
}

function addForm() {
  const name = el("input", { placeholder: "Name", required: true, "aria-label": "Account name" });
  const kind = el(
    "select",
    { "aria-label": "Account type" },
    el("option", { value: "asset" }, "Bank account"),
    el("option", { value: "liability" }, "Credit card / loan"),
    el("option", { value: "expense" }, "Spending category"),
    el("option", { value: "income" }, "Income category"),
  );
  const form = el(
    "form",
    {
      class: "stack",
      onsubmit: async (e) => {
        e.preventDefault();
        try {
          await nestegg.action("account.create", { name: name.value, kind: kind.value });
          nestegg.toast(`Added ${name.value}`);
        } catch (err) {
          nestegg.toast(err.message, "error");
        }
      },
    },
    name,
    el("div", { class: "row" }, kind, el("button", { class: "btn primary", type: "submit" }, "Add")),
  );
  return el("details", {}, el("summary", { class: "muted" }, "Add account or category"), form);
}

nestegg.ready.then(render);
nestegg.onData(render);
nestegg.state.on("account_id", render);
