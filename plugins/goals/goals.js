// Savings goals page: a card per goal with progress, what to save this month,
// a box to set more aside, and a form to add or change a goal.
"use strict";
const { el, moneyText } = nestegg;

let editing = null; // goal_id being edited, "new" for a new goal, or null

const dateText = (d) => new Date(`${d}T00:00:00`).toLocaleDateString(undefined, { month: "long", day: "numeric", year: "numeric" });
const centsText = (c) => nestegg.amountText(c);

async function run(command, args, done) {
  try {
    const r = await nestegg.command(command, args);
    if (done) nestegg.toast(done(r));
    return r;
  } catch (e) {
    nestegg.toast(e.message, "error");
    return null;
  }
}

function form(o, g) {
  const name = el("input", { "aria-label": "Goal name", value: g?.name ?? "", placeholder: "e.g. Trip to England" });
  const target = el("input", { "aria-label": "Amount", value: g ? centsText(g.target_cents) : "", placeholder: "2000.00", inputmode: "decimal" });
  const due = el("input", { "aria-label": "Date", type: "date", value: g?.due ?? "" });
  const saved = el("input", { "aria-label": "Set aside so far", value: g ? centsText(g.saved_cents) : "", placeholder: "0.00", inputmode: "decimal" });
  const account = el("select", { "aria-label": "Account it's kept in" },
    el("option", { value: "" }, "No account"),
    o.candidates.map((c) => el("option", { value: String(c.id), selected: g?.account_id === c.id }, c.path)));
  const save = async () => {
    const t = nestegg.parseMoney(target.value);
    const s = saved.value.trim() === "" ? 0 : nestegg.parseMoney(saved.value);
    if (t === null || t <= 0) return nestegg.toast("Amount: type what the goal costs, like 2000", "error");
    if (s === null || s < 0) return nestegg.toast("Set aside so far: type an amount, like 250", "error");
    const args = { name: name.value, target_cents: t, due: due.value, account_id: account.value ? Number(account.value) : null, saved_cents: s };
    if (g) args.goal_id = g.goal_id;
    const r = await nestegg.command("save_goal", args).catch((e) => (nestegg.toast(e.message, "error"), null));
    if (!r) return;
    nestegg.toast(`Saved ${r.name}`);
    editing = null;
    render();
  };
  return el("div", { class: "card stack" },
    el("div", { class: "goal-name" }, g ? `Change ${g.name}` : "New goal"),
    el("div", { class: "form" },
      el("label", {}, "Name", name),
      el("label", {}, "Amount", target),
      el("label", {}, "Needed by", due),
      el("label", { title: "The savings account the money is kept in. Its monthly amount becomes that account's saving target in the budget." }, "Kept in", account),
      el("label", {}, "Set aside so far", saved)),
    el("div", { class: "row" },
      el("button", { class: "btn primary small", onclick: save }, g ? "Save" : "Add goal"),
      el("button", { class: "btn ghost small", onclick: () => ((editing = null), render()) }, "Cancel"),
      el("span", { class: "spacer" }),
      g ? el("button", { class: "btn ghost small", onclick: () => confirm(`Delete ${g.name}?`) && ((editing = null), run("delete_goal", { goal_id: g.goal_id }, () => `Deleted ${g.name}`)) }, "Delete goal") : null));
}

function card(g) {
  const ratio = Math.min(1, g.saved_cents / g.target_cents);
  const amount = el("input", { "aria-label": `Set aside for ${g.name}`, placeholder: "Amount", inputmode: "decimal" });
  const add = () => {
    const c = nestegg.parseMoney(amount.value);
    if (c === null || c === 0) return nestegg.toast("Type an amount, like 500 (or -50 to take some back)", "error");
    run("add_to_goal", { goal_id: g.goal_id, amount_cents: c }, (r) => `${r.name}: ${moneyText(r.saved_cents)} set aside`);
  };
  amount.addEventListener("keydown", (e) => e.key === "Enter" && add());
  const next =
    g.status === "done" ? el("div", { class: "next" }, "Done: the whole amount is set aside.")
    : g.status === "overdue" ? el("div", { class: "next late" }, `The date has passed with ${moneyText(g.left_cents)} still to go.`)
    : el("div", { class: "next" }, el("strong", {}, `Save ${moneyText(g.monthly_cents)} this month`),
        g.months_left > 1 ? ` (${moneyText(g.left_cents)} over ${g.months_left} months)` : " (the last month)");
  return el("div", { class: "card goal" },
    el("div", {},
      el("div", { class: "goal-name" }, g.name),
      el("div", { class: "meta" }, `By ${dateText(g.due)}`, g.account_name ? ` · kept in ${g.account_name}` : "")),
    el("div", { class: "amounts" },
      el("span", { class: "big" }, moneyText(g.saved_cents)),
      el("span", { class: "muted" }, `of ${moneyText(g.target_cents)}`)),
    el("div", { class: "progress", title: `${Math.round(ratio * 100)}% set aside` }, el("span", { style: `width:${(ratio * 100).toFixed(1)}%` })),
    next,
    el("div", { class: "row" }, amount, el("button", { class: "btn small", onclick: add }, "Set aside"),
      el("span", { class: "spacer" }),
      el("button", { class: "btn ghost small", onclick: () => ((editing = g.goal_id), render()) }, "Change")));
}

function accountsTable(o) {
  if (!o.accounts.length) return null;
  return el("div", { class: "card stack" },
    el("h3", { style: "margin:0" }, "Where the money is"),
    el("p", { class: "muted", style: "margin:0" }, "Set aside is what your goals count as theirs; free is the rest of the account."),
    el("div", { class: "table-wrap" }, el("table", { class: "data" },
      el("thead", {}, el("tr", {}, el("th", {}, "Account"), el("th", { class: "num" }, "Balance"), el("th", { class: "num" }, "Set aside"), el("th", { class: "num" }, "Free"))),
      el("tbody", {}, o.accounts.map((a) => el("tr", {},
        el("td", {}, a.name),
        el("td", { class: "num" }, moneyText(a.balance_cents)),
        el("td", { class: "num" }, moneyText(a.set_aside_cents)),
        el("td", { class: "num" }, el("span", { class: a.free_cents < 0 ? "neg-text" : "" }, moneyText(a.free_cents)),
          a.free_cents < 0 ? el("div", { class: "muted small" }, "More is set aside than the account holds") : null)))))));
}

async function render() {
  let o;
  try {
    o = await nestegg.command("overview", {});
  } catch (e) {
    return nestegg.toast(e.message, "error");
  }
  const app = document.getElementById("app");
  const editingGoal = o.goals.find((g) => g.goal_id === editing);
  app.replaceChildren(...[
    el("div", { class: "row" },
      el("h2", { style: "margin:0" }, "Savings goals"),
      el("span", { class: "spacer" }),
      editing === null ? el("button", { class: "btn primary small", onclick: () => ((editing = "new"), render()) }, "New goal") : null),
    editing === "new" ? form(o, null) : editingGoal ? form(o, editingGoal) : null,
    o.goals.length
      ? el("div", { class: "goals" }, o.goals.map(card))
      : editing === null ? el("p", { class: "muted" }, "No goals yet. Add one: what it's for, how much, and when you need it.") : null,
    accountsTable(o),
  ].filter(Boolean));
}

nestegg.ready.then(render);
nestegg.onData(render);
