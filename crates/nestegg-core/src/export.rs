//! Export the whole book, so data is never locked in: CSV with one row per
//! posting, and a plain-text journal that hledger and ledger-cli read.

use std::io::Write;

use rusqlite::Connection;

use crate::{Book, Error, Result};

/// One posting with its transaction, in book order.
struct Row {
    transaction_id: i64,
    date: String,
    payee: String,
    transaction_memo: String,
    account: String,
    kind: String,
    amount_cents: i64,
    currency: String,
    /// Digits after the point in the account's currency.
    decimals: u32,
    value_cents: i64,
    memo: String,
    cleared: bool,
}

fn rows(conn: &Connection) -> Result<Vec<Row>> {
    let mut stmt = conn.prepare(
        "SELECT p.transaction_id, p.date, COALESCE(p.payee, ''), COALESCE(p.transaction_memo, ''),
                a.path, a.kind, p.amount_cents, p.currency, p.value_cents,
                COALESCE(p.memo, ''), p.cleared, a.decimals
         FROM v_postings p JOIN v_accounts a ON a.id = p.account_id
         ORDER BY p.date, p.transaction_id, p.posting_id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Row {
                transaction_id: r.get(0)?,
                date: r.get(1)?,
                payee: r.get(2)?,
                transaction_memo: r.get(3)?,
                account: r.get(4)?,
                kind: r.get(5)?,
                amount_cents: r.get(6)?,
                currency: r.get(7)?,
                value_cents: r.get(8)?,
                memo: r.get(9)?,
                cleared: r.get(10)?,
                decimals: r.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The book's currency and how many digits follow its point.
fn book_currency(conn: &Connection) -> Result<(String, u32)> {
    Ok(
        conn.query_row("SELECT currency, decimals FROM v_book", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?,
    )
}

/// An amount in a currency's smallest unit as a decimal: -8743 with 2
/// places is "-87.43"; 1500 yen (0 places) is "1500".
fn decimal(cents: i64, places: u32) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let c = cents.unsigned_abs();
    if places == 0 {
        return format!("{sign}{c}");
    }
    let unit = 10u64.pow(places);
    format!(
        "{sign}{}.{:0width$}",
        c / unit,
        c % unit,
        width = places as usize
    )
}

fn io(e: std::io::Error) -> Error {
    Error::Io(format!("writing the export: {e}"))
}

// ---- CSV -------------------------------------------------------------------

/// Write every posting as CSV with a header row. `amount` is in the account's
/// `currency`; `value` is the same posting in the book's currency.
pub fn csv(book: &Book, out: &mut impl Write) -> Result<()> {
    let conn = book.conn();
    let (book_currency, book_places) = book_currency(conn)?;
    writeln!(
        out,
        "date,transaction_id,payee,transaction_memo,account,account_kind,amount,currency,value,book_currency,memo,cleared"
    )
    .map_err(io)?;
    for r in rows(conn)? {
        let fields = [
            r.date,
            r.transaction_id.to_string(),
            r.payee,
            r.transaction_memo,
            r.account,
            r.kind,
            decimal(r.amount_cents, r.decimals),
            r.currency,
            decimal(r.value_cents, book_places),
            book_currency.clone(),
            r.memo,
            (r.cleared as u8).to_string(),
        ];
        let line: Vec<String> = fields.iter().map(|f| csv_field(f)).collect();
        writeln!(out, "{}", line.join(",")).map_err(io)?;
    }
    Ok(())
}

/// Quote a field when it needs it (RFC 4180), and defuse text a spreadsheet
/// would run as a formula.
fn csv_field(s: &str) -> String {
    let s = match s.chars().next() {
        Some('=' | '+' | '@' | '\t' | '\r') => format!("'{s}"),
        // A leading minus is a negative amount; only text gets the quote.
        Some('-') if s.parse::<f64>().is_err() => format!("'{s}"),
        _ => s.to_string(),
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

// ---- ledger journal --------------------------------------------------------

/// Write a journal for hledger and ledger-cli: account declarations with
/// their type, the book's exchange rates as `P` lines, and every
/// transaction. A posting in another currency than the book's carries its
/// value as a total cost (`@@`), so each transaction balances exactly as it
/// does in Nestegg.
pub fn ledger(book: &Book, out: &mut impl Write) -> Result<()> {
    let conn = book.conn();
    let (book_currency, book_places) = book_currency(conn)?;
    writeln!(
        out,
        "; Exported from Nestegg. Amounts in {book_currency} unless marked.\n"
    )
    .map_err(io)?;

    let mut stmt = conn.prepare(
        "SELECT c.currency, COALESCE(d.decimals, 2) FROM (
             SELECT currency FROM v_book UNION SELECT currency FROM accounts
             UNION SELECT currency FROM prices) c
         LEFT JOIN v_currencies d ON d.code = c.currency ORDER BY 1",
    )?;
    let currencies = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // The format hledger shows each commodity in: its number of decimals.
    // hledger needs a point even with none ("1000." for yen).
    for (c, places) in &currencies {
        writeln!(
            out,
            "commodity {}{} {}",
            decimal(1000 * 10i64.pow(*places), *places),
            if *places == 0 { "." } else { "" },
            commodity(c)
        )
        .map_err(io)?;
    }
    writeln!(out).map_err(io)?;

    let mut stmt = conn.prepare("SELECT path, kind FROM v_accounts ORDER BY path")?;
    let accounts = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (path, kind) in &accounts {
        let ty = match kind.as_str() {
            "asset" => "Asset",
            "liability" => "Liability",
            "income" => "Revenue",
            "expense" => "Expense",
            _ => "Equity",
        };
        writeln!(out, "account {}  ; type: {ty}", account_name(path)).map_err(io)?;
    }

    let mut stmt =
        conn.prepare("SELECT date, currency, rate FROM prices ORDER BY date, currency")?;
    let prices = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !prices.is_empty() {
        writeln!(out).map_err(io)?;
    }
    for (date, currency, rate) in prices {
        writeln!(
            out,
            "P {date} {} {} {}",
            commodity(&currency),
            trim_rate(rate),
            commodity(&book_currency)
        )
        .map_err(io)?;
    }

    let rows = rows(conn)?;
    let mut i = 0;
    while i < rows.len() {
        let id = rows[i].transaction_id;
        let end = rows[i..]
            .iter()
            .position(|r| r.transaction_id != id)
            .map_or(rows.len(), |n| i + n);
        let txn = &rows[i..end];
        let first = &txn[0];
        let all_cleared = txn.iter().all(|r| r.cleared);
        write!(
            out,
            "\n{}{} {}",
            first.date,
            if all_cleared { " *" } else { "" },
            one_line(&first.payee)
        )
        .map_err(io)?;
        if !first.transaction_memo.is_empty() {
            write!(out, "  ; {}", one_line(&first.transaction_memo)).map_err(io)?;
        }
        writeln!(out).map_err(io)?;
        for r in txn {
            let mark = if r.cleared && !all_cleared { "* " } else { "" };
            let mut line = format!(
                "    {mark}{}  {} {}",
                account_name(&r.account),
                decimal(r.amount_cents, r.decimals),
                commodity(&r.currency)
            );
            if r.currency != book_currency && r.amount_cents != 0 {
                line += &format!(
                    " @@ {} {}",
                    decimal(r.value_cents.abs(), book_places),
                    commodity(&book_currency)
                );
            }
            if !r.memo.is_empty() {
                line += &format!("  ; {}", one_line(&r.memo));
            }
            writeln!(out, "{line}").map_err(io)?;
        }
        i = end;
    }
    Ok(())
}

/// An account name the journal format can hold: two spaces or a tab end the
/// name, and a leading bracket or parenthesis would make it virtual.
fn account_name(path: &str) -> String {
    let mut s = one_line(path).replace('\t', " ");
    while s.contains("  ") {
        s = s.replace("  ", " ");
    }
    s.trim_start_matches(['(', '['])
        .trim_end_matches([')', ']'])
        .trim()
        .to_string()
}

/// A commodity symbol, quoted when it isn't plain letters.
fn commodity(c: &str) -> String {
    if !c.is_empty() && c.chars().all(|ch| ch.is_alphabetic()) {
        c.to_string()
    } else {
        format!("\"{}\"", c.replace('"', ""))
    }
}

fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

/// A rate without trailing zeros, up to 10 decimal places.
fn trim_rate(rate: f64) -> String {
    let s = format!("{rate:.10}");
    let s = s.trim_end_matches('0');
    s.strip_suffix('.').unwrap_or(s).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_fields_are_quoted_and_formulas_defused() {
        assert_eq!(csv_field("Groceries"), "Groceries");
        assert_eq!(csv_field("-87.43"), "-87.43");
        assert_eq!(csv_field("Smith, J"), "\"Smith, J\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("=HYPERLINK(1)"), "'=HYPERLINK(1)");
        assert_eq!(csv_field("-cmd"), "'-cmd");
    }

    #[test]
    fn decimals_and_names() {
        assert_eq!(decimal(-8743, 2), "-87.43");
        assert_eq!(decimal(5, 2), "0.05");
        assert_eq!(decimal(-5, 2), "-0.05");
        assert_eq!(decimal(-1500, 0), "-1500");
        assert_eq!(decimal(2500, 3), "2.500");
        assert_eq!(decimal(7, 3), "0.007");
        assert_eq!(
            account_name("Expenses:Food  and\tdrink"),
            "Expenses:Food and drink"
        );
        assert_eq!(account_name("(Savings)"), "Savings");
        assert_eq!(trim_rate(1.35), "1.35");
        assert_eq!(trim_rate(2.0), "2");
        assert_eq!(commodity("CAD"), "CAD");
    }
}
