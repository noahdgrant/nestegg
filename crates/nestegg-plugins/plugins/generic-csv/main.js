// Generic CSV parser.
//
// Reads a bank's CSV export using a column mapping. Give the mapping on the
// first import for an account; it is saved and reused after that.
//
// Mapping fields (columns are header names, or 0-based numbers when the
// file has no header row):
//   date         column with the date                       (required)
//   date_format  "YYYY-MM-DD", "MM/DD/YYYY", "DD/MM/YYYY", "YYYYMMDD"
//                (optional when dates are already YYYY-MM-DD)
//   amount       one signed amount column, OR
//   debit/credit two columns: money out / money in, both positive
//   payee        column, or a list of columns joined with spaces (required)
//   memo         column (optional)
//   bank_id      column with the bank's transaction id (optional, best for
//                spotting duplicates)
//   negate       true to flip signs, e.g. credit cards that show purchases
//                as positive
//   header       false when the file has no header row (default true)
//   skip_rows    lines to skip before the header (default 0)
//   decimal      "," for amounts like 1.234,56 (default ".")

function parseCsv(text) {
  const rows = [];
  let row = [];
  let field = "";
  let quoted = false;
  let i = 0;
  if (text.charCodeAt(0) === 0xfeff) i = 1; // byte order mark
  for (; i < text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c === '"') {
        if (text[i + 1] === '"') {
          field += '"';
          i++;
        } else quoted = false;
      } else field += c;
    } else if (c === '"') quoted = true;
    else if (c === ",") {
      row.push(field);
      field = "";
    } else if (c === "\n" || c === "\r") {
      if (c === "\r" && text[i + 1] === "\n") i++;
      row.push(field);
      rows.push(row);
      row = [];
      field = "";
    } else field += c;
  }
  if (field !== "" || row.length) {
    row.push(field);
    rows.push(row);
  }
  return rows.filter((r) => r.some((f) => f.trim() !== ""));
}

function toCents(raw, decimal, where, places) {
  let s = String(raw ?? "").trim();
  if (s === "") return null;
  let neg = false;
  if (/^\(.*\)$/.test(s)) {
    neg = true;
    s = s.slice(1, -1);
  }
  s = s.replace(/[$€£\s]/g, "");
  s = decimal === "," ? s.replace(/\./g, "").replace(",", ".") : s.replace(/,/g, "");
  if (s.endsWith("-")) {
    neg = !neg;
    s = s.slice(0, -1);
  }
  if (s.startsWith("-")) {
    neg = !neg;
    s = s.slice(1);
  } else if (s.startsWith("+")) s = s.slice(1);
  if (!/^\d+(\.\d+)?$/.test(s) && !/^\.\d+$/.test(s)) {
    throw new Error(`${where}: can't read amount "${raw}"`);
  }
  const [whole, frac = ""] = s.split(".");
  // In the account currency's smallest unit: cents, or yen for JPY.
  const cents = Number(whole || "0") * 10 ** places + Number((frac + "0".repeat(places)).slice(0, places) || "0");
  return neg ? -cents : cents;
}

function toDate(raw, format, where) {
  const s = String(raw ?? "").trim();
  let y, m, d, x;
  if (!format || format === "YYYY-MM-DD") {
    x = s.match(/^(\d{4})-(\d{1,2})-(\d{1,2})/);
    if (x) [, y, m, d] = x;
  } else if (format === "MM/DD/YYYY" || format === "DD/MM/YYYY") {
    x = s.match(/^(\d{1,2})[\/.-](\d{1,2})[\/.-](\d{4})/);
    if (x) [, m, d, y] = format === "MM/DD/YYYY" ? x : [x[0], x[2], x[1], x[3]];
  } else if (format === "YYYYMMDD") {
    x = s.match(/^(\d{4})(\d{2})(\d{2})/);
    if (x) [, y, m, d] = x;
  } else {
    throw new Error(`unknown date_format "${format}"`);
  }
  if (!x) {
    const hint = format ? `as ${format}` : "; set date_format in the mapping";
    throw new Error(`${where}: can't read date "${s}" ${hint}`);
  }
  const iso = `${y}-${String(m).padStart(2, "0")}-${String(d).padStart(2, "0")}`;
  const check = new Date(iso + "T00:00:00Z");
  if (isNaN(check) || check.toISOString().slice(0, 10) !== iso) {
    throw new Error(`${where}: "${s}" is not a real date`);
  }
  return iso;
}

plugin.parse = (text, options) => {
  const accountKey = String(options.account_id);
  let mapping = options.mapping;
  const lines = parseCsv(text);
  const m0 = mapping ?? nestegg.db.get("mappings", accountKey) ?? {};
  const skip = m0.skip_rows ?? 0;
  const hasHeader = m0.header !== false;
  const header = hasHeader ? (lines[skip] ?? []).map((h) => h.trim()) : [];

  if (mapping) nestegg.db.put("mappings", accountKey, mapping);
  else mapping = nestegg.db.get("mappings", accountKey);
  if (!mapping) {
    throw new Error(
      "No column mapping saved for this account yet. Pass one, for example " +
        '{"date":"Date","amount":"Amount","payee":"Description"}. ' +
        `Columns in this file: ${JSON.stringify(header)}`,
    );
  }

  const col = (name, required) => {
    if (name === undefined || name === null) {
      if (required) throw new Error(`mapping needs a "${required}" column`);
      return -1;
    }
    if (typeof name === "number") return name;
    const i = header.indexOf(String(name).trim());
    if (i < 0) {
      throw new Error(`column "${name}" not found; columns are ${JSON.stringify(header)}`);
    }
    return i;
  };

  const dateCol = col(mapping.date, "date");
  const payeeCols = (Array.isArray(mapping.payee) ? mapping.payee : [mapping.payee]).map((p) =>
    col(p, "payee"),
  );
  const amountCol = col(mapping.amount);
  const debitCol = col(mapping.debit);
  const creditCol = col(mapping.credit);
  if (amountCol < 0 && debitCol < 0 && creditCol < 0) {
    throw new Error('mapping needs "amount", or "debit" and "credit"');
  }
  const memoCol = col(mapping.memo);
  const idCol = col(mapping.bank_id);

  const id = Number(options.account_id);
  const places = Number.isInteger(id)
    ? (nestegg.query(`SELECT decimals FROM v_accounts WHERE id = ${id}`)[0]?.decimals ?? 2)
    : 2;

  const out = [];
  const body = lines.slice(skip + (hasHeader ? 1 : 0));
  body.forEach((r, n) => {
    const where = `line ${skip + (hasHeader ? 2 : 1) + n}`;
    let cents;
    if (amountCol >= 0) cents = toCents(r[amountCol], mapping.decimal, where, places);
    else {
      const out_ = toCents(r[debitCol], mapping.decimal, where, places) ?? 0;
      const in_ = toCents(r[creditCol], mapping.decimal, where, places) ?? 0;
      cents = in_ - Math.abs(out_);
    }
    if (cents === null) return; // blank amount: not a transaction
    if (mapping.negate) cents = -cents;
    out.push({
      date: toDate(r[dateCol], mapping.date_format, where),
      amount_cents: cents,
      payee: payeeCols
        .map((i) => (r[i] ?? "").trim())
        .filter(Boolean)
        .join(" "),
      memo: memoCol >= 0 ? (r[memoCol] ?? "").trim() || null : null,
      bank_id: idCol >= 0 ? (r[idCol] ?? "").trim() || null : null,
    });
  });
  return out;
};
