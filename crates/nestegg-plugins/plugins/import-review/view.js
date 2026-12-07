// Import & review page: import a bank file, then approve or change the
// category of each imported transaction. Logic lives in main.js commands.
"use strict";
const { el, money } = nestegg;
const AUTO_APPROVE = 0.8;

async function accounts() {
  return nestegg.query("SELECT id, name, kind, path FROM v_accounts WHERE archived = 0 ORDER BY path");
}

async function renderImport() {
  const all = await accounts();
  const banks = all.filter((a) => a.kind === "asset" || a.kind === "liability");
  const labels = nestegg.accountLabels(all);
  const box = document.getElementById("import");
  if (banks.length === 0) {
    box.replaceChildren(el("h2", {}, "Import"), el("p", { class: "muted" }, "Add a bank account first (Accounts page)."));
    return;
  }
  const account = el(
    "select",
    { "aria-label": "Import into account" },
    banks.map((a) => el("option", { value: a.id, selected: a.id === nestegg.state.get("account_id") }, labels.get(a.id))),
  );
  const file = el("input", { type: "file", accept: ".csv,text/csv", "aria-label": "Bank file" });
  const mapping = el("textarea", {
    rows: 3,
    "aria-label": "Column mapping",
    placeholder: '{"date": "Date", "amount": "Amount", "payee": "Description"}',
  });
  const mappingBox = el(
    "details",
    {},
    el("summary", { class: "muted" }, "Column mapping (only needed the first time for an account)"),
    mapping,
  );
  const message = el("p", { class: "muted" });
  const go = el("button", { class: "btn primary" }, "Import");
  go.addEventListener("click", async () => {
    const f = file.files[0];
    if (!f) return nestegg.toast("Choose a file first", "error");
    let parsed;
    if (mapping.value.trim()) {
      try {
        parsed = JSON.parse(mapping.value);
      } catch (e) {
        mappingBox.open = true;
        return nestegg.toast(`Mapping is not valid JSON: ${e.message}`, "error");
      }
    }
    go.disabled = true;
    message.textContent = "Importing…";
    try {
      const r = await nestegg.importFile({
        account_id: Number(account.value),
        file_name: f.name,
        text: await f.text(),
        mapping: parsed,
      });
      message.textContent = `Imported ${r.created.length}, skipped ${r.skipped} already imported.`;
      file.value = "";
    } catch (e) {
      message.textContent = e.message.split("\n")[0];
      if (/mapping|column/i.test(e.message)) mappingBox.open = true;
    } finally {
      go.disabled = false;
    }
  });
  box.replaceChildren(
    el("h2", {}, "Import a bank file"),
    el("div", { class: "row" }, account, file, go),
    mappingBox,
    message,
  );
}

// Categories picked but not approved yet, by transaction id. Approving one
// reloads the list, so the others are kept here rather than in their selects.
const picked = new Map();
let approveChosen = null;
function showChosen() {
  if (!approveChosen) return;
  approveChosen.style.display = picked.size ? "" : "none";
  approveChosen.textContent = `Approve ${picked.size} chosen`;
}

function categoryPicker(item, all) {
  const chosen = picked.get(item.transaction_id) ?? (item.uncategorized ? item.suggestion?.category_id : item.category_id);
  const labels = nestegg.accountLabels(all);
  const group = (label, kinds) =>
    el(
      "optgroup",
      { label },
      all
        .filter((a) => kinds.includes(a.kind) && a.id !== item.account_id)
        .map((a) => el("option", { value: a.id, selected: a.id === chosen }, labels.get(a.id))),
    );
  const select = el(
    "select",
    { "aria-label": `Category for ${item.payee}` },
    el("option", { value: "", selected: chosen === undefined || chosen === null }, "Choose…"),
    group("Spending", ["expense"]),
    group("Income", ["income"]),
    group("Transfer to/from", ["asset", "liability"]),
  );
  select.addEventListener("change", () => {
    if (select.value) picked.set(item.transaction_id, Number(select.value));
    else picked.delete(item.transaction_id);
    showChosen();
  });
  return select;
}

async function renderReview() {
  const [items, all] = await Promise.all([nestegg.command("list"), accounts()]);
  const box = document.getElementById("review");
  // Forget picks for transactions that have left the list.
  const listed = new Set(items.map((i) => i.transaction_id));
  for (const id of picked.keys()) if (!listed.has(id)) picked.delete(id);
  if (items.length === 0) {
    box.replaceChildren(el("div", { class: "empty" }, "Nothing to review."));
    return;
  }
  const confident = items.filter((i) => i.uncategorized && i.suggestion?.confidence >= AUTO_APPROVE).length;
  const approveAll = el(
    "button",
    {
      class: "btn",
      disabled: confident === 0,
      onclick: async () => {
        try {
          const r = await nestegg.command("approve_all", { min_confidence: AUTO_APPROVE });
          nestegg.toast(`Approved ${r.approved}`);
        } catch (e) {
          nestegg.toast(e.message, "error");
        }
      },
    },
    `Approve ${confident} confident suggestion${confident === 1 ? "" : "s"}`,
  );
  approveChosen = el(
    "button",
    {
      class: "btn primary",
      onclick: async () => {
        const chosen = [...picked].map(([transaction_id, category_id]) => ({ transaction_id, category_id }));
        try {
          await nestegg.command("approve", { items: chosen });
          nestegg.toast(`Approved ${chosen.length}`);
        } catch (e) {
          nestegg.toast(e.message, "error");
        }
      },
    },
  );
  showChosen();

  const rows = items.map((item) => {
    const picker = categoryPicker(item, all);
    const s = item.suggestion;
    return el(
      "tr",
      {},
      el("td", { class: "muted" }, item.date),
      el("td", {}, item.payee, el("div", { class: "muted" }, item.account_name)),
      el("td", { class: "num" }, money(item.amount_cents, item.currency)),
      el("td", {}, picker),
      el(
        "td",
        {},
        s
          ? el("span", { class: "chip", title: `${s.reason} (from ${s.source})` },
              `${s.category_name} · ${Math.round(s.confidence * 100)}%`)
          : el("span", { class: "muted" }, "no suggestion"),
      ),
      el(
        "td",
        {},
        el("button", {
          class: "btn small primary",
          text: "Approve",
          onclick: async () => {
            if (!picker.value) return nestegg.toast(`Pick a category for ${item.payee}`, "error");
            try {
              await nestegg.command("approve", {
                transaction_id: item.transaction_id,
                category_id: Number(picker.value),
              });
            } catch (e) {
              nestegg.toast(e.message, "error");
            }
          },
        }),
      ),
    );
  });

  box.replaceChildren(
    el("div", { class: "row" }, el("h2", {}, `To review (${items.length})`), el("span", { class: "spacer" }), approveChosen, approveAll),
    el(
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
          el("th", { class: "num" }, "Amount"),
          el("th", {}, "Category"),
          el("th", {}, "Suggestion"),
          el("th", {}),
        ),
      ),
      el("tbody", {}, rows),
    ),
  );
}

function render() {
  renderImport().catch((e) => nestegg.toast(e.message, "error"));
  renderReview().catch((e) => nestegg.toast(e.message, "error"));
}

nestegg.ready.then(render);
// Re-render the review list on changes; keep the import form (and its file).
nestegg.onData(() => renderReview().catch((e) => nestegg.toast(e.message, "error")));
