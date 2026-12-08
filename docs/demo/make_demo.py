#!/usr/bin/env python3
"""Build a demo book with made-up data and screenshot the app's pages for the README.

    python3 docs/demo/make_demo.py            # uses `nestegg` on PATH
    NESTEGG=target/debug/nestegg python3 docs/demo/make_demo.py

Everything goes in a temporary folder; your own book is never opened. The pictures land in
docs/assets/. Dates are relative to today, so the newest month is always the current one.
"""

import datetime as dt
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

NESTEGG = os.environ.get("NESTEGG", "nestegg")
ASSETS = Path(__file__).resolve().parent.parent / "assets"
WORK = Path(tempfile.mkdtemp(prefix="nestegg-demo-"))
ENV = {
    **os.environ,
    "NESTEGG_BOOK": str(WORK / "book.sqlite"),
    "NESTEGG_CONFIG": str(WORK / "config"),
    "NESTEGG_ACTOR": "user",
}
ENV.pop("NESTEGG_GROUP", None)


def nestegg(*args):
    out = subprocess.run([NESTEGG, *args], env=ENV, check=True, capture_output=True, text=True)
    return json.loads(out.stdout) if out.stdout.strip() else None


def action(_name, **args):
    return nestegg("action", _name, json.dumps(args))["result"]["result"]


def run(plugin, command, **args):
    return nestegg("run", plugin, command, json.dumps(args))["result"]


def account(name, kind, parent=None):
    return action("account.create", name=name, kind=kind, parent_id=parent)["id"]


def month_start(offset):
    """The first day of the month `offset` months from this one (0 is this month)."""
    today = dt.date.today()
    y, m = divmod(today.year * 12 + today.month - 1 + offset, 12)
    return dt.date(y, m + 1, 1)


def main():
    action("book.set_currency", currency="CAD")

    chequing = account("Chequing", "asset")
    savings = account("Emergency fund", "asset")
    tfsa = account("TFSA", "asset")
    visa = account("Visa", "liability")
    salary = account("Salary", "income")
    home = account("Home", "expense")
    rent = account("Rent", "expense", home)
    utilities = account("Utilities", "expense", home)
    internet = account("Phone and internet", "expense", home)
    food = account("Food", "expense")
    groceries = account("Groceries", "expense", food)
    dining = account("Dining out", "expense", food)
    gas = account("Gas", "expense")
    fun = account("Fun", "expense")

    def spend(date, payee, acct, cents, category):
        action("transaction.create", date=str(date), payee=payee, account_id=acct,
               amount_cents=cents, category_id=category)

    def transfer(date, payee, src, dst, cents):
        action("transaction.create", date=str(date), payee=payee, postings=[
            {"account_id": src, "amount_cents": -cents},
            {"account_id": dst, "amount_cents": cents},
        ])

    today = dt.date.today()
    for offset in range(-3, 1):
        m = month_start(offset)
        day = lambda d: m.replace(day=d)  # noqa: E731
        dates = [day(d) for d in (1, 3, 5, 8, 11, 14, 15, 18, 21, 24, 27, 28)]
        if offset == 0:
            dates = [d for d in dates if d <= today]
        wiggle = 1 + 0.07 * (offset % 3)
        plan = {
            day(1): [("Landlord", chequing, -185000, rent)],
            day(3): [("Hydro", chequing, -9400 - 800 * offset, utilities),
                     ("NO FRILLS", visa, -int(11240 * wiggle), groceries)],
            day(5): [("Rogers", visa, -9500, internet), ("Shell", visa, -5810, gas)],
            day(8): [("Thai Basil", visa, -int(4650 * wiggle), dining)],
            day(11): [("FRESHCO", visa, -int(9875 * wiggle), groceries)],
            day(14): [("Cineplex", visa, -3600, fun)],
            day(15): [("ACME Payroll", chequing, 312500, salary)],
            day(18): [("Petro-Canada", visa, -int(6120 * wiggle), gas),
                      ("NO FRILLS", visa, -int(13490 * wiggle), groceries)],
            day(21): [("Pizza Nova", visa, -int(3880 * wiggle), dining)],
            day(24): [("FRESHCO", visa, -int(8210 * wiggle), groceries)],
            day(27): [("Board game café", visa, -4400, fun)],
            day(28): [("ACME Payroll", chequing, 312500, salary)],
        }
        for date in dates:
            for payee, acct, cents, category in plan.get(date, []):
                spend(date, payee, acct, cents, category)
        if day(15) <= today:
            transfer(day(15), "To emergency fund", chequing, savings, 40000)
            transfer(day(15), "TFSA contribution", chequing, tfsa, 50000)
        if day(21) <= today:
            transfer(day(21), "Visa payment", chequing, visa, 60000)

    # A few starting balances, from before the demo's records.
    opening = account("Opening balances", "equity")
    start = month_start(-3)
    for acct, cents in ((chequing, 420000), (savings, 800000), (tfsa, 1500000)):
        transfer(start, "Opening balance", opening, acct, cents)

    # Budget: targets on the groups and on saving.
    for category, kind, value in ((home, "fixed", 215000), (food, "fixed", 55000),
                                  (gas, "fixed", 12000), (fun, "fixed", 10000),
                                  (savings, "fixed", 40000), (tfsa, "fixed", 50000)):
        run("budget", "set_target", category_id=category, kind=kind, value=value)

    # Investments and a goal.
    run("investments", "set_account", account_id=tfsa, type="tfsa", owner="Alex",
        before_cents=1500000)
    run("investments", "update_value", account_id=tfsa, value_cents=1712000,
        date=str(month_start(-1)))
    run("investments", "update_value", account_id=tfsa, value_cents=1748000)
    run("goals", "save_goal", name="Summer trip", target_cents=300000,
        due=str(month_start(6)), account_id=savings, saved_cents=90000)

    # Three bank lines imported and waiting for review.
    csv = WORK / "visa.csv"
    csv.write_text("Date,Description,Amount\n"
                   f"{today},NO FRILLS #3412,-64.20\n"
                   f"{today},SHELL C01234,-48.90\n"
                   f"{today},AMAZON.CA,-27.99\n")
    nestegg("import", str(csv), "--account", str(visa), "--mapping",
            json.dumps({"date": "Date", "payee": "Description", "amount": "Amount"}))

    ASSETS.mkdir(exist_ok=True)
    shots = WORK / "shots"
    for page, extra in (("accounts", ["--state", f"account_id={chequing}"]),
                        # Last month's budget, which is complete.
                        ("budget", ["--click", "‹"]),
                        ("spending", []), ("review", []),
                        ("investments", []), ("goals", [])):
        nestegg("screenshot", page, "--theme", "light", "--width", "1280", "--height", "800",
                "--out", str(shots), *extra)
        shutil.copy(shots / f"{page}-light.png", ASSETS / f"{page}.png")
        print(f"docs/assets/{page}.png")
    shutil.rmtree(WORK)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as e:
        sys.exit(f"{' '.join(e.cmd)} failed:\n{e.stderr}")
