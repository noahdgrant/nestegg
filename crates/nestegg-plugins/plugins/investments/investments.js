// Investments page: each investment account's contributions, value and
// growth, an "Update value" box, value over time, and contribution room.
"use strict";
const { el, svg, money, moneyText } = nestegg;

let editing = null; // account_id whose settings are open
const HEIGHT = 260;
const MARGIN = { top: 16, right: 12, bottom: 28, left: 64 };

const signed = (cents) => el("span", { class: cents < 0 ? "neg-text" : "pos" }, `${cents < 0 ? "−" : "+"}${moneyText(Math.abs(cents))}`);
const pct = (p) => (p == null ? "" : ` (${p > 0 ? "+" : ""}${p.toFixed(1)}%)`);
const monthLabel = (m) => new Date(`${m}-01T00:00:00`).toLocaleDateString(undefined, { month: "short", year: "2-digit" });
const shortMoney = (cents) => {
  const d = nestegg.units(cents);
  return Math.abs(d) >= 1000 ? `$${(d / 1000).toFixed(d % 1000 === 0 ? 0 : 1)}k` : `$${Math.round(d)}`;
};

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

function summary(o) {
  const item = (label, value) => el("div", {}, el("div", { class: "label" }, label), el("div", { class: "big" }, value));
  return el(
    "div",
    { class: "summary" },
    item("Worth", moneyText(o.totals.value_cents)),
    item("Put in (net)", moneyText(o.totals.net_cents)),
    item("Growth", el("span", {}, signed(o.totals.growth_cents), el("span", { class: "muted", style: "font-size:14px" }, pct(o.totals.growth_pct)))),
  );
}

function updateBox(a) {
  const input = el("input", { "aria-label": `New value of ${a.name}`, placeholder: "Value today", inputmode: "decimal" });
  const save = async () => {
    const cents = nestegg.parseMoney(input.value);
    if (cents === null) return nestegg.toast("Type the value, like 32491.20", "error");
    await run("update_value", { account_id: a.account_id, value_cents: cents }, (r) =>
      r.change_cents === 0 ? `${a.name} is already ${moneyText(cents)}` : `${a.name}: ${r.change_cents > 0 ? "up" : "down"} ${moneyText(Math.abs(r.change_cents))}`);
  };
  input.addEventListener("keydown", (e) => e.key === "Enter" && save());
  return el("div", { class: "update" }, input, el("button", { class: "btn small", onclick: save }, "Update"));
}

function settingsRow(a, o, owners) {
  const type = el("select", { "aria-label": `Type of ${a.name}` },
    Object.entries(o.types).map(([k, v]) => el("option", { value: k, selected: k === a.type }, v)));
  const owner = el("input", { "aria-label": `Owner of ${a.name}`, placeholder: "Whose, e.g. Alex", value: a.owner ?? "", list: "owners" });
  const before = el("input", {
    "aria-label": `Contributed to ${a.name} before your records`,
    placeholder: "0.00",
    inputmode: "decimal",
    value: a.before_cents ? nestegg.amountText(a.before_cents) : "",
  });
  const save = async () => {
    const cents = before.value.trim() === "" ? 0 : nestegg.parseMoney(before.value);
    if (cents === null || cents < 0) return nestegg.toast("Contributions before your records: type an amount, like 25000", "error");
    const r = await run("set_account", { account_id: a.account_id, type: type.value, owner: owner.value, before_cents: cents }, () => `Saved ${a.name}`);
    if (r) editing = null;
  };
  return el("tr", { class: "settings-row" }, el("td", { colspan: 6 },
    el("datalist", { id: "owners" }, owners.map((n) => el("option", { value: n }))),
    el("div", { class: "settings" },
      el("label", {}, "Type", type),
      el("label", {}, "Owner", owner),
      el("label", { title: "What you put in before the first transaction Nestegg has, so it isn't counted as growth" }, "Put in before your records", before),
      el("button", { class: "btn small", onclick: save }, "Save"),
      el("button", { class: "btn ghost small", onclick: () => ((editing = null), render()) }, "Cancel"),
      el("span", { class: "spacer" }),
      el("button", { class: "btn ghost small", onclick: () => run("remove_account", { account_id: a.account_id }, () => `${a.name} is no longer listed here`) }, "Remove from Investments"))));
}

function accountsTable(o, owners) {
  const rows = [];
  for (const a of o.accounts) {
    rows.push(el(
      "tr",
      {},
      el("td", {}, el("strong", {}, a.name),
        el("div", { class: "muted small" }, [a.type_name, a.owner].filter(Boolean).join(" · "),
          a.last_value_update ? ` · value updated ${a.last_value_update}` : " · value never updated")),
      el("td", { class: "num" }, moneyText(a.net_cents),
        a.before_cents ? el("div", { class: "muted small" }, `incl. ${moneyText(a.before_cents)} before records`) : null),
      el("td", { class: "num" }, el("strong", {}, moneyText(a.value_cents))),
      el("td", { class: "num" }, signed(a.growth_cents), el("div", { class: "muted small" }, pct(a.growth_pct))),
      el("td", {}, updateBox(a)),
      el("td", {}, el("button", { class: "btn ghost small", "aria-expanded": String(editing === a.account_id), onclick: () => ((editing = editing === a.account_id ? null : a.account_id), render()) }, "Settings")),
    ));
    if (editing === a.account_id) rows.push(settingsRow(a, o, owners));
  }
  const add = el("select", { "aria-label": "Add an investment account" },
    el("option", { value: "" }, "Add an account…"),
    o.candidates.map((c) => el("option", { value: c.id }, c.path)));
  add.addEventListener("change", async () => {
    if (!add.value) return;
    const id = Number(add.value);
    if (await run("set_account", { account_id: id }, () => "Added; set its type and owner in Settings")) editing = id;
  });
  return el("div", { class: "stack" },
    el("div", { class: "table-wrap" }, el("table", { class: "data" },
      el("thead", {}, el("tr", {}, el("th", {}, "Account"), el("th", { class: "num" }, "Put in (net)"), el("th", { class: "num" }, "Worth"),
        el("th", { class: "num" }, "Growth"), el("th", {}, "Update value"), el("th", {}))),
      el("tbody", {}, rows))),
    o.candidates.length ? el("div", {}, add) : null);
}

function chart(o, width) {
  const h = o.history;
  const ids = Object.keys(h.value);
  const all = [...h.total, ...h.net, ...ids.flatMap((id) => h.value[id])];
  const max = Math.max(1, ...all);
  const min = Math.min(0, ...all);
  const raw = (max - min) / 5;
  const pow = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((f) => f * pow).find((s) => s >= raw);
  const top = Math.ceil(max / step) * step;
  const bottom = Math.floor(min / step) * step;
  const plotW = width - MARGIN.left - MARGIN.right;
  const plotH = HEIGHT - MARGIN.top - MARGIN.bottom;
  const x = (i) => MARGIN.left + (h.months.length === 1 ? plotW / 2 : (plotW * i) / (h.months.length - 1));
  const y = (c) => MARGIN.top + plotH - ((c - bottom) / (top - bottom)) * plotH;
  const path = (vals) => vals.map((v, i) => `${i ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`).join("");
  const parts = [];
  for (let v = bottom; v <= top + 1; v += step) {
    parts.push(svg("line", { class: "grid", x1: MARGIN.left, x2: width - MARGIN.right, y1: y(v), y2: y(v) }));
    parts.push(svg("text", { x: MARGIN.left - 8, y: y(v) + 4, "text-anchor": "end" }, shortMoney(v)));
  }
  const every = Math.ceil(h.months.length / Math.max(1, Math.floor(plotW / 70)));
  h.months.forEach((m, i) => {
    const lastLabel = i === h.months.length - 1 && (h.months.length - 1) % every >= Math.ceil(every / 2);
    if (i % every === 0 || lastLabel) {
      parts.push(svg("text", { x: x(i), y: HEIGHT - 8, "text-anchor": "middle" }, monthLabel(m)));
    }
  });
  if (ids.length > 1) {
    o.accounts.forEach((a, i) => {
      parts.push(svg("path", { class: "acct", d: path(h.value[a.account_id]), stroke: `var(--series-${(i % 8) + 1})` },
        svg("title", {}, a.name)));
    });
  }
  parts.push(svg("path", { class: "net", d: path(h.net) }, svg("title", {}, "Put in (net)")));
  parts.push(svg("path", { class: "total", d: path(h.total) }, svg("title", {}, "Worth")));
  const lastI = h.months.length - 1;
  parts.push(svg("circle", { cx: x(lastI), cy: y(h.total[lastI]), r: 3.5, fill: "var(--text)" },
    svg("title", {}, `${monthLabel(h.months[lastI])}: ${moneyText(h.total[lastI])}`)));
  return svg("svg", { width, height: HEIGHT, role: "img", "aria-label": "Investment value and money put in, by month" }, parts);
}

function chartCard(o) {
  if (!o.history.months.length) return null;
  const holder = el("div", { id: "chart" });
  const keys = [
    el("span", {}, el("span", { class: "key", style: "border-top:2.5px solid var(--text)" }), "Worth"),
    el("span", {}, el("span", { class: "key", style: "border-top:2px dashed var(--muted)" }), "Put in (net)"),
    ...(o.accounts.length > 1
      ? o.accounts.map((a, i) => el("span", {}, el("span", { class: "key", style: `border-top:1.5px solid var(--series-${(i % 8) + 1})` }), a.name))
      : []),
  ];
  const card = el("div", { class: "card stack" }, el("strong", {}, "Value over time"), holder, el("div", { class: "legend" }, keys),
    el("p", { class: "muted small", style: "margin:0" }, "Month-end values. The gap between the lines is growth; it moves when you update a value."));
  requestAnimationFrame(() => holder.replaceChildren(chart(o, holder.clientWidth || 600)));
  return card;
}

function roomCard(o, owners) {
  const year = new Date().getFullYear();
  const rows = o.room.map((r) => {
    const used = Math.max(0, Math.min(1, r.room_cents ? r.used_cents / r.room_cents : 1));
    return el("tr", {},
      el("td", {}, `${r.owner} · ${r.type_name} · ${r.year}`),
      el("td", { class: "num" }, moneyText(r.room_cents)),
      el("td", { class: "num" }, moneyText(r.used_cents)),
      el("td", { class: "num" }, r.left_cents < 0 ? el("strong", { class: "neg-text" }, `${moneyText(-r.left_cents)} over`) : moneyText(r.left_cents)),
      el("td", {}, el("div", { class: `room-bar${r.left_cents < 0 ? " over" : ""}` }, el("span", { style: `width:${(used * 100).toFixed(1)}%` }))),
      el("td", {}, el("button", { class: "btn ghost small", "aria-label": `Remove ${r.owner} ${r.type_name} ${r.year}`,
        onclick: () => run("set_room", { owner: r.owner, type: r.type, year: r.year, room_cents: null }) }, "×")));
  });
  const owner = el("input", { "aria-label": "Whose room", placeholder: "Whose, e.g. Alex", list: "room-owners", value: owners[0] ?? "" });
  const type = el("select", { "aria-label": "Room type" },
    ["tfsa", "rrsp", "fhsa"].map((t) => el("option", { value: t }, o.types[t])));
  const yr = el("input", { "aria-label": "Year", value: String(year), inputmode: "numeric", style: "width:80px" });
  const amount = el("input", { "aria-label": "Room", placeholder: "Room, e.g. 7000", inputmode: "decimal", style: "width:150px" });
  const add = () => {
    const cents = nestegg.parseMoney(amount.value);
    if (cents === null) return nestegg.toast("Type the room, like 7000", "error");
    run("set_room", { owner: owner.value, type: type.value, year: Number(yr.value), room_cents: cents }, () => "Room saved");
  };
  return el("div", { class: "card stack" },
    el("strong", {}, "Contribution room"),
    el("p", { class: "muted", style: "margin:0" },
      "Enter each person's room for the year from CRA My Account (it already counts last year's withdrawals). Nestegg subtracts that year's contributions to their accounts of that type. Moving money between two of their accounts of the same type uses no room. RRSP contributions in the first 60 days of a year can count for the year before; Nestegg counts them in the year they happened."),
    rows.length
      ? el("div", { class: "table-wrap" }, el("table", { class: "data" },
          el("thead", {}, el("tr", {}, el("th", {}, "Room"), el("th", { class: "num" }, "Available"), el("th", { class: "num" }, "Used"), el("th", { class: "num" }, "Left"), el("th", {}), el("th", {}))),
          el("tbody", {}, rows)))
      : null,
    el("datalist", { id: "room-owners" }, owners.map((n) => el("option", { value: n }))),
    el("div", { class: "settings" }, owner, type, yr, amount, el("button", { class: "btn small", onclick: add }, "Save room")));
}

async function render() {
  const app = document.getElementById("app");
  let o;
  try {
    o = await nestegg.command("overview", {});
  } catch (e) {
    app.replaceChildren(el("div", { class: "empty" }, e.message));
    return;
  }
  const owners = [...new Set([...o.accounts.map((a) => a.owner), ...o.room.map((r) => r.owner)].filter(Boolean))];
  const head = el("h2", { style: "margin:0" }, "Investments");
  if (!o.accounts.length) {
    const add = el("select", { "aria-label": "Add an investment account" },
      el("option", { value: "" }, "Choose an account…"), o.candidates.map((c) => el("option", { value: c.id }, c.path)));
    add.addEventListener("change", () => add.value && run("set_account", { account_id: Number(add.value) }, () => "Added"));
    app.replaceChildren(head, el("div", { class: "card stack" },
      el("p", { style: "margin:0" }, "Add the accounts that hold investments, like a TFSA or RRSP. Then update their value from your broker now and then, and see what you put in against what they're worth."),
      el("div", {}, add)));
    return;
  }
  app.replaceChildren(head, summary(o), accountsTable(o, owners), chartCard(o) ?? "", roomCard(o, owners));
}

let resizeTimer;
window.addEventListener("resize", () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(render, 150);
});
nestegg.ready.then(render);
nestegg.onData(render);
