// First run. A new book (no transactions, no accounts of its own) gets a short
// welcome: start fresh (currency, accounts and categories, then a first bank
// import), move from GnuCash (preview, then import), or look around. A book
// that has accounts but no currency chosen yet is only asked its currency.
// Uses shell.js's api(), toast(), load(), `current` and `token`.
"use strict";

// `nestegg screenshot` opens the shell with ?nosetup so the welcome doesn't
// cover the pages it captures.
let setupAsked = new URLSearchParams(location.search).has("nosetup");
let setupStep = null;
let setupCurrency = null;
let gnucashFile = null;

const REGION_CURRENCY = {
  US: "USD", CA: "CAD", GB: "GBP", AU: "AUD", NZ: "NZD", JP: "JPY", CH: "CHF", IN: "INR",
  MX: "MXN", BR: "BRL", SE: "SEK", NO: "NOK", DK: "DKK", ZA: "ZAR", SG: "SGD", HK: "HKD",
  CN: "CNY", KR: "KRW", PL: "PLN", CZ: "CZK", HU: "HUF", IL: "ILS", PH: "PHP",
};
const EURO = "AT BE CY DE EE ES FI FR GR HR IE IT LT LU LV MT NL PT SI SK".split(" ");

const ACCOUNT_TYPES = [
  ["bank", "Bank account", "asset"],
  ["savings", "Savings", "asset"],
  ["card", "Credit card", "liability"],
  ["loan", "Loan or mortgage", "liability"],
  ["investment", "Investment", "asset"],
  ["cash", "Cash", "asset"],
];
const STARTER_ACCOUNTS = [
  { name: "Chequing", type: "bank", on: true },
  { name: "Savings", type: "savings", on: true },
  { name: "Credit card", type: "card", on: true },
];
const STARTER_CATEGORIES = [
  ["Groceries", "expense", true], ["Rent or mortgage", "expense", true], ["Utilities", "expense", true],
  ["Phone and internet", "expense", true], ["Transportation", "expense", true], ["Dining out", "expense", true],
  ["Entertainment", "expense", true], ["Shopping", "expense", true], ["Health", "expense", true],
  ["Subscriptions", "expense", false], ["Gifts and giving", "expense", false], ["Travel", "expense", false],
  ["Salary", "income", true], ["Other income", "income", false],
];

/** A small element builder (the shell has no kit). */
function h(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") node.className = v;
    else if (k === "text") node.textContent = v;
    else if (k.startsWith("on") && typeof v === "function") node.addEventListener(k.slice(2), v);
    else if (k === "value") node.value = v;
    else if (k === "checked") node.checked = !!v;
    else if (v === true) node.setAttribute(k, "");
    else node.setAttribute(k, String(v));
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    node.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return node;
}

function guessCurrency() {
  try {
    const region = new Intl.Locale(navigator.language).maximize().region;
    return EURO.includes(region) ? "EUR" : REGION_CURRENCY[region] || "USD";
  } catch {
    return "USD";
  }
}

function currencySelect(selected) {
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
  return h("select", { id: "setup-currency", required: true },
    codes.map((code) => {
      const name = names?.of(code);
      return h("option", { value: code, selected: code === selected }, name && name !== code ? `${code} — ${name}` : code);
    }));
}

function laterThisVisit() {
  try {
    return sessionStorage.getItem("nestegg-setup-later") === "1";
  } catch {
    return false;
  }
}

function putOff() {
  try {
    sessionStorage.setItem("nestegg-setup-later", "1");
  } catch {
    /* asked again on reload */
  }
}

/** Called by the shell after each load of /state. */
function askForSetup() {
  const dialog = document.getElementById("setup");
  if (setupAsked || dialog.open) return;
  const book = current.book || {};
  if (book.needs_setup && !laterThisVisit()) {
    setupAsked = true;
    showSetup("start");
  } else if (book.needs_currency && !laterThisVisit()) {
    setupAsked = true;
    showSetup("currency-only");
  }
}

/** Something else changed the book (a CLI import, another tab): stop asking
 * questions that no longer apply. */
async function recheckSetup() {
  const dialog = document.getElementById("setup");
  if (!dialog.open || !["start", "currency", "currency-only", "gnucash"].includes(setupStep)) return;
  try {
    const state = await api("/state");
    if (setupStep === "currency-only" ? !state.book?.needs_currency : !state.book?.needs_setup) dialog.close();
  } catch {
    /* keep asking */
  }
}

function closeSetup(hash) {
  document.getElementById("setup").close();
  setupStep = null;
  if (hash !== undefined) location.hash = hash;
}

function showSetup(step) {
  const dialog = document.getElementById("setup");
  setupStep = step;
  const body = document.getElementById("setup-body");
  body.replaceChildren(...STEPS[step]().filter(Boolean));
  dialog.classList.toggle("wide", step === "accounts");
  if (!dialog.open) dialog.showModal();
  body.querySelector("[autofocus], button.primary, input, select")?.focus();
}

async function chooseCurrency(currency) {
  if (currency === current.book?.currency && !current.book?.needs_currency) return true;
  try {
    await api("/book/currency", { currency });
    setupCurrency = currency;
    return true;
  } catch (e) {
    toast(e.message);
    return false;
  }
}

async function postBytes(path, bytes) {
  const res = await fetch("/api" + path, {
    method: "POST",
    headers: { "content-type": "application/octet-stream", "x-nestegg-token": token },
    body: bytes,
  });
  const json = await res.json().catch(() => ({ error: res.statusText }));
  if (!res.ok) throw new Error(json.error || res.statusText);
  return json;
}

/** "Your book is saved in …  Change": the folder can be chosen before
 * anything goes in. */
function bookWhere() {
  const where = h("code", {}, "…");
  api("/book/location").then((l) => (where.textContent = l.folder)).catch(() => where.parentElement?.remove());
  return h("p", { class: "setup-where muted" }, "Your book is saved in ", where, ". ",
    h("button", { type: "button", class: "btn ghost small", onclick: () => openSettings() }, "Change"));
}

const STEPS = {
  start: () => [
    h("h2", { id: "setup-title" }, "Welcome to Nestegg"),
    h("p", {}, "Let's get your money in. It takes a few minutes."),
    h("div", { class: "choices" },
      h("button", { type: "button", class: "choice", onclick: () => showSetup(current.book?.needs_currency ? "currency" : "accounts") },
        h("strong", {}, "Start fresh"),
        h("span", {}, "Pick your accounts and categories, then import a file from your bank.")),
      h("button", { type: "button", class: "choice", onclick: () => showSetup("gnucash") },
        h("strong", {}, "Move from GnuCash"),
        h("span", {}, "Bring over your accounts, transactions, cleared status and exchange rates.")),
      h("button", {
        type: "button",
        class: "choice",
        onclick: () => (putOff(), current.book?.needs_currency ? showSetup("currency-only") : closeSetup()),
      },
      h("strong", {}, "Look around first"),
      h("span", {}, "Explore with an empty book. This comes back next time you open Nestegg."))),
    bookWhere(),
  ],

  currency: () => {
    const select = currencySelect(guessCurrency());
    return [
      h("h2", { id: "setup-title" }, "Your currency"),
      h("p", {}, "Which currency do you keep your books in? Totals, budgets and reports use it. You can still have accounts in other currencies."),
      h("label", {}, "Book currency", select),
      h("div", { class: "setup-actions" },
        h("button", { type: "button", class: "btn ghost", onclick: () => showSetup("start") }, "Back"),
        h("span", { class: "spacer" }),
        h("button", {
          type: "button",
          class: "btn primary",
          onclick: async () => (await chooseCurrency(select.value)) && showSetup("accounts"),
        }, "Next")),
    ];
  },

  "currency-only": () => {
    const select = currencySelect(guessCurrency());
    return [
      h("h2", { id: "setup-title" }, "Your currency"),
      h("p", {}, "Which currency do you keep your books in? Totals, budgets and reports use it. You can still have accounts in other currencies."),
      h("label", {}, "Book currency", select),
      h("p", { class: "muted" }, "This can only be changed until you record your first transaction."),
      h("div", { class: "setup-actions" },
        h("button", { type: "button", class: "btn ghost", onclick: () => (putOff(), closeSetup()) }, "Later"),
        h("button", {
          type: "button",
          class: "btn primary",
          onclick: async () => {
            if (!(await chooseCurrency(select.value))) return;
            closeSetup();
            toast(`Your book is in ${select.value}`, "info");
            await load();
          },
        }, "Use this currency")),
    ];
  },

  accounts: () => {
    const book = setupCurrency || current.book?.currency || "USD";
    const rows = h("div", {});
    const addAccountRow = (a) => {
      const on = h("input", { type: "checkbox", checked: a.on, "aria-label": `Create ${a.name || "this account"}` });
      const name = h("input", { type: "text", value: a.name, placeholder: "Name, e.g. Joint chequing", "aria-label": "Account name" });
      const type = h("select", { "aria-label": "Account type" },
        ACCOUNT_TYPES.map(([id, label]) => h("option", { value: id, selected: id === a.type }, label)));
      const cur = h("input", { type: "text", class: "cur-in", value: book, maxlength: 3, "aria-label": "Currency", title: "Currency of this account" });
      name.addEventListener("input", () => (on.checked = name.value.trim() !== ""));
      const row = h("div", { class: "acct-row" }, on, name, type, cur);
      row.read = () => {
        const kind = ACCOUNT_TYPES.find(([id]) => id === type.value)[2];
        const currency = cur.value.trim().toUpperCase();
        return on.checked && name.value.trim()
          ? { name: name.value.trim(), kind, currency: currency && currency !== book ? currency : null }
          : null;
      };
      rows.append(row);
      return name;
    };
    STARTER_ACCOUNTS.forEach(addAccountRow);

    const cats = h("div", { class: "cats" });
    const addCategory = (name, kind, on) => {
      const box = h("input", { type: "checkbox", checked: on });
      const chip = h("label", { class: "cat", title: kind === "income" ? "Income" : "Spending" }, box, name);
      chip.read = () => (box.checked ? { name, kind } : null);
      cats.append(chip);
    };
    STARTER_CATEGORIES.forEach(([n, k, on]) => addCategory(n, k, on));
    const newCat = h("input", { type: "text", placeholder: "Another category, e.g. Childcare", "aria-label": "New category" });
    const newKind = h("select", { "aria-label": "New category type" },
      h("option", { value: "expense" }, "Spending"), h("option", { value: "income" }, "Income"));
    const addCat = () => {
      const n = newCat.value.trim();
      if (!n) return;
      addCategory(n, newKind.value, true);
      newCat.value = "";
      newCat.focus();
    };
    newCat.addEventListener("keydown", (e) => e.key === "Enter" && (e.preventDefault(), addCat()));

    const create = async (ev) => {
      const accounts = [...rows.children].map((r) => r.read()).filter(Boolean);
      const categories = [...cats.children].map((c) => c.read()).filter(Boolean);
      if (!accounts.length) return toast("Pick or name at least one account where your money is");
      ev.target.disabled = true;
      try {
        await api("/setup/accounts", { accounts: [...accounts, ...categories] });
        toast(`Created ${accounts.length + categories.length} accounts and categories`, "info");
        showSetup("import");
        load();
      } catch (e) {
        toast(e.message);
        ev.target.disabled = false;
      }
    };

    return [
      h("h2", { id: "setup-title" }, "Your accounts"),
      h("div", { class: "scroll" },
        h("fieldset", {},
          h("legend", {}, "Where your money is"),
          h("p", { class: "muted" }, "Bank accounts, cards, loans: one for each statement you get. Rename them to match yours."),
          rows,
          h("button", { type: "button", class: "btn small", onclick: () => addAccountRow({ name: "", type: "bank", on: false }).focus() }, "Add another account")),
        h("fieldset", {},
          h("legend", {}, "What you spend on and earn"),
          h("p", { class: "muted" }, "Categories to sort transactions into. Add, rename or group them later on the Budget and Accounts pages."),
          cats,
          h("div", { class: "add-row" }, newCat, newKind, h("button", { type: "button", class: "btn small", onclick: addCat }, "Add")))),
      h("div", { class: "setup-actions" },
        h("button", { type: "button", class: "btn ghost", onclick: () => showSetup("start") }, "Back"),
        h("span", { class: "spacer" }),
        h("button", { type: "button", class: "btn primary", onclick: create }, "Create accounts")),
    ];
  },

  import: () => [
    h("h2", { id: "setup-title" }, "Bring in your transactions"),
    h("p", {}, "Download recent transactions from your bank's website as a CSV file, one file per account, and import it on the Import & review page. The first time, you tell Nestegg which columns are the date, amount and description; it remembers for that account."),
    h("p", {}, "As you sort imported transactions into categories, Nestegg learns and suggests them for the next file."),
    h("div", { class: "choices" },
      h("button", { type: "button", class: "choice", onclick: () => closeSetup("review") },
        h("strong", {}, "Import a bank file"),
        h("span", {}, "Go to Import & review.")),
      h("button", { type: "button", class: "choice", onclick: () => closeSetup("accounts") },
        h("strong", {}, "Add transactions by hand"),
        h("span", {}, "Go to Accounts and type them into an account's register."))),
    h("div", { class: "setup-actions" },
      h("button", { type: "button", class: "btn ghost", onclick: () => closeSetup() }, "Done")),
  ],

  gnucash: () => {
    const status = h("div", {});
    const importBtn = h("button", { type: "button", class: "btn primary", disabled: true }, "Import");
    const file = h("input", { type: "file", accept: ".gnucash,.xml,.gz,application/gzip,application/xml", "aria-label": "GnuCash file" });
    file.addEventListener("change", async () => {
      gnucashFile = file.files[0] || null;
      importBtn.disabled = true;
      if (!gnucashFile) return status.replaceChildren();
      status.replaceChildren(h("p", { class: "muted" }, "Checking the file…"));
      try {
        const r = await postBytes("/setup/gnucash?dry_run=true", await gnucashFile.arrayBuffer());
        status.replaceChildren(gnucashReport(r, true));
        importBtn.disabled = !r.balances_match;
      } catch (e) {
        status.replaceChildren(h("div", { class: "report bad" }, e.message));
      }
    });
    importBtn.addEventListener("click", async () => {
      if (!gnucashFile) return;
      importBtn.disabled = true;
      importBtn.textContent = "Importing…";
      // The import's change event must not close the dialog as answered.
      setupStep = "gnucash-importing";
      try {
        const r = await postBytes("/setup/gnucash", await gnucashFile.arrayBuffer());
        await load();
        const body = document.getElementById("setup-body");
        setupStep = "gnucash-done";
        body.replaceChildren(
          h("h2", { id: "setup-title" }, "Your GnuCash book is in"),
          gnucashReport(r, false),
          h("p", {}, "One Undo (top right) removes the whole import."),
          h("div", { class: "setup-actions" },
            h("button", { type: "button", class: "btn ghost", onclick: () => closeSetup("review") }, "Import a bank file next"),
            h("button", { type: "button", class: "btn primary", onclick: () => closeSetup("accounts") }, "See my accounts")));
      } catch (e) {
        status.replaceChildren(h("div", { class: "report bad" }, e.message));
        importBtn.textContent = "Import";
        setupStep = "gnucash";
      }
    });
    return [
      h("h2", { id: "setup-title" }, "Move from GnuCash"),
      h("p", {}, "Choose your GnuCash book. Nestegg checks it first and shows what it will bring over; nothing changes until you press Import."),
      h("p", { class: "muted" }, "GnuCash saves books as compressed XML by default. A book saved as SQLite needs File > Save As > XML in GnuCash first. Your book's currency becomes Nestegg's."),
      h("label", {}, "GnuCash file", file),
      status,
      h("div", { class: "setup-actions" },
        h("button", { type: "button", class: "btn ghost", onclick: () => showSetup("start") }, "Back"),
        h("span", { class: "spacer" }),
        importBtn),
    ];
  },
};

/** What a GnuCash import did, or would do. */
function gnucashReport(r, preview) {
  const span = r.first_date ? ` from ${r.first_date} to ${r.last_date}` : "";
  const items = [
    `${r.transactions_created} ${r.transactions_created === 1 ? "transaction" : "transactions"}${span}`,
    `${r.accounts_created} ${r.accounts_created === 1 ? "account" : "accounts"}, in ${r.currency}` +
      (Object.keys(r.foreign_accounts || {}).length
        ? ` (and ${Object.entries(r.foreign_accounts).map(([c, n]) => `${n} in ${c}`).join(", ")})`
        : ""),
  ];
  if (r.rates_imported) items.push(`${r.rates_imported} exchange rates`);
  if (r.uncategorized_transactions) items.push(`${r.uncategorized_transactions} from GnuCash's Imbalance account go to Uncategorized`);
  if (r.accounts_archived?.length) items.push(`${r.accounts_archived.length} hidden accounts are archived`);
  for (const s of r.skipped || []) items.push(`Skipped: ${s}`);
  for (const n of r.notes || []) items.push(n);
  return h("div", { class: "report" },
    h("strong", {}, preview ? "Ready to import:" : "Imported:"),
    h("ul", {}, items.map((t) => h("li", {}, t))),
    r.balances_match
      ? h("div", {}, "Every balance matches GnuCash.")
      : h("div", { class: "bad" }, "Some balances don't match GnuCash, so it can't be imported."));
}
