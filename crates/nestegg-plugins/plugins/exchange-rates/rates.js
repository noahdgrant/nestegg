// Exchange rates page: per currency, the latest rate and its history (rates
// set with price.set, and those implied by transfers between currencies),
// plus a form to add a rate. Set rates can be changed or removed.
"use strict";
const { el } = nestegg;

const SHOWN = 8; // rows per currency before "Show all"
const expanded = new Set();
let editing = null; // "CUR|date" of the set rate being changed

const dateText = (d) => new Date(`${d}T00:00:00`).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
/** Enough digits to tell rates apart: 1.3950, 0.009100, 4.5000. */
const rateText = (r) => {
  const n = Number(r);
  const digits = n >= 1 ? 4 : Math.min(8, 3 + Math.ceil(-Math.log10(n)));
  return n.toLocaleString(undefined, { minimumFractionDigits: Math.min(digits, 4), maximumFractionDigits: digits });
};
const today = () => new Date().toLocaleDateString("en-CA");

async function act(name, args, done) {
  try {
    await nestegg.action(name, args);
    if (done) nestegg.toast(done);
    return true;
  } catch (e) {
    nestegg.toast(e.message, "error");
    return false;
  }
}

function parseRate(text) {
  const n = Number(String(text).trim().replace(",", "."));
  return Number.isFinite(n) && n > 0 ? n : null;
}

async function load() {
  const book = nestegg.currency();
  const [rates, accounts] = await Promise.all([
    nestegg.query("SELECT date, currency, rate, source FROM v_rates ORDER BY currency, date DESC, source"),
    nestegg.query(
      `SELECT currency, COUNT(*) AS n, group_concat(name, ', ') AS names FROM v_accounts
       WHERE archived = 0 AND currency <> (SELECT currency FROM v_book) GROUP BY currency`,
    ),
  ]);
  const byCurrency = new Map();
  for (const a of accounts) byCurrency.set(a.currency, { currency: a.currency, accounts: a, rates: [] });
  for (const r of rates) {
    if (!byCurrency.has(r.currency)) byCurrency.set(r.currency, { currency: r.currency, accounts: null, rates: [] });
    byCurrency.get(r.currency).rates.push(r);
  }
  return { book, currencies: [...byCurrency.values()].sort((a, b) => a.currency.localeCompare(b.currency)) };
}

function addForm(data) {
  const known = data.currencies.map((c) => c.currency);
  const currency = el("input", { "aria-label": "Currency", list: "known-currencies", placeholder: "USD", value: known[0] ?? "", maxlength: 3, style: "text-transform:uppercase" });
  const date = el("input", { "aria-label": "Date", type: "date", value: today() });
  const rate = el("input", { "aria-label": "Rate", placeholder: "1.35", inputmode: "decimal" });
  const unit = el("span", {}, `1 ${currency.value || "…"} =`);
  currency.addEventListener("input", () => (unit.textContent = `1 ${currency.value.toUpperCase() || "…"} =`));
  const add = async () => {
    const code = currency.value.trim().toUpperCase();
    const r = parseRate(rate.value);
    if (!/^[A-Z]{3}$/.test(code)) return nestegg.toast("Currency: a three-letter code, like USD", "error");
    if (code === data.book) return nestegg.toast(`${code} is the book's currency; it needs no rate`, "error");
    if (r === null) return nestegg.toast(`Rate: how many ${data.book} one ${code} was worth, like 1.35`, "error");
    if (!date.value) return nestegg.toast("Pick the date of the rate", "error");
    if (await act("price.set", { date: date.value, currency: code, rate: r }, `Saved 1 ${code} = ${rateText(r)} ${data.book}`)) rate.value = "";
  };
  rate.addEventListener("keydown", (e) => e.key === "Enter" && add());
  return el("div", { class: "card stack" },
    el("h3", {}, "Add a rate"),
    el("div", { class: "form" },
      el("label", {}, "Currency", currency),
      el("label", {}, "Date", date),
      el("label", { class: "wide" }, "Rate", el("span", { class: "rate-input" }, unit, rate, el("span", {}, data.book))),
      el("div", { class: "actions-cell" }, el("button", { class: "btn primary", onclick: add }, "Add rate"))),
    el("datalist", { id: "known-currencies" }, known.map((c) => el("option", { value: c }))),
    el("p", { class: "meta" }, `For a transaction in another currency, Nestegg uses the rate nearest its date, preferring an earlier one; balances use the latest. Rates your transfers between currencies were made at count too, so set a rate only when no transfer gives one.`));
}

function rateRow(data, c, r) {
  const key = `${c.currency}|${r.date}`;
  const set = r.source === "price";
  if (set && editing === key) {
    const input = el("input", { "aria-label": `Rate for ${c.currency} on ${r.date}`, value: String(r.rate), inputmode: "decimal", style: "width:110px" });
    const save = async () => {
      const v = parseRate(input.value);
      if (v === null) return nestegg.toast(`Rate: how many ${data.book} one ${c.currency} was worth`, "error");
      if (await act("price.set", { date: r.date, currency: c.currency, rate: v }, `Saved 1 ${c.currency} = ${rateText(v)} ${data.book}`)) editing = null;
    };
    input.addEventListener("keydown", (e) => (e.key === "Enter" ? save() : e.key === "Escape" && ((editing = null), render())));
    setTimeout(() => input.focus(), 0);
    return el("tr", {},
      el("td", {}, dateText(r.date)),
      el("td", { class: "num" }, input),
      el("td", { class: "muted" }, "Set"),
      el("td", { class: "actions" },
        el("button", { class: "btn primary small", onclick: save }, "Save"), " ",
        el("button", { class: "btn ghost small", onclick: () => ((editing = null), render()) }, "Cancel")));
  }
  return el("tr", {},
    el("td", {}, dateText(r.date)),
    el("td", { class: "num" }, rateText(r.rate)),
    el("td", { class: "muted", title: set ? "Set by hand" : "The rate a transfer between currencies was made at" }, set ? "Set" : "Transfer"),
    el("td", { class: "actions" }, set
      ? [
          el("button", { class: "btn ghost small", onclick: () => ((editing = key), render()) }, "Edit"),
          el("button", {
            class: "btn ghost small",
            title: "Remove this rate",
            "aria-label": `Remove the ${c.currency} rate of ${dateText(r.date)}`,
            onclick: () => act("price.delete", { date: r.date, currency: c.currency }, `Removed the ${c.currency} rate of ${dateText(r.date)}`),
          }, "✕"),
        ]
      : null));
}

function currencyCard(data, c) {
  const latest = c.rates[0];
  const all = expanded.has(c.currency);
  const rows = all ? c.rates : c.rates.slice(0, SHOWN);
  const used = c.accounts ? `${c.accounts.n === 1 ? "Account" : "Accounts"}: ${c.accounts.names}` : "No open accounts use it";
  return el("div", { class: "card stack" },
    el("div", { class: "cur-head" },
      el("span", { class: "cur-code" }, c.currency),
      latest ? el("span", { class: "meta" }, `latest ${dateText(latest.date)}`) : null),
    latest
      ? el("div", { class: "latest" }, `1 ${c.currency} = ${rateText(latest.rate)} ${data.book}`)
      : el("div", { class: "empty" }, `No rate yet. Add one below, or record a transfer between a ${data.book} account and a ${c.currency} one; until then ${c.currency} balances aren't counted in totals.`),
    el("div", { class: "meta" }, used),
    c.rates.length
      ? el("div", { class: "scroll-x" },
          el("table", { class: "data" },
            el("thead", {}, el("tr", {}, el("th", {}, "Date"), el("th", { class: "num" }, "Rate"), el("th", {}, "Source"), el("th", {}))),
            el("tbody", {}, rows.map((r) => rateRow(data, c, r)))))
      : null,
    c.rates.length > SHOWN
      ? el("button", {
          class: "btn ghost small",
          onclick: () => (all ? expanded.delete(c.currency) : expanded.add(c.currency), render()),
        }, all ? "Show fewer" : `Show all ${c.rates.length}`)
      : null);
}

async function render() {
  const app = document.getElementById("app");
  let data;
  try {
    data = await load();
  } catch (e) {
    app.replaceChildren(el("div", { class: "card" }, `Couldn't load rates: ${e.message}`));
    return;
  }
  app.replaceChildren(
    el("h2", {}, "Exchange rates"),
    el("p", { class: "muted" }, `Totals and budgets are in ${data.book}, the book's currency. Accounts in another currency keep their own amounts, and these rates say what they're worth in ${data.book}.`),
    data.currencies.length
      ? el("div", { class: "currencies" }, data.currencies.map((c) => currencyCard(data, c)))
      : el("div", { class: "card empty" }, `All your accounts are in ${data.book}, so there's nothing to convert. When you add an account in another currency, its rates show here.`),
    addForm(data),
  );
}

nestegg.ready.then(render);
nestegg.onData(render);
