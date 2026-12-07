use std::path::{Path, PathBuf};

/// Plugins that ship with Nestegg: (id, [(file name, contents)]).
pub const DEFAULT_PLUGINS: &[(&str, &[(&str, &str)])] = &[
    (
        "generic-csv",
        &[
            (
                "manifest.json",
                include_str!("../plugins/generic-csv/manifest.json"),
            ),
            ("main.js", include_str!("../plugins/generic-csv/main.js")),
        ],
    ),
    (
        "history-classifier",
        &[
            (
                "manifest.json",
                include_str!("../plugins/history-classifier/manifest.json"),
            ),
            (
                "main.js",
                include_str!("../plugins/history-classifier/main.js"),
            ),
        ],
    ),
    (
        "import-review",
        &[
            (
                "manifest.json",
                include_str!("../plugins/import-review/manifest.json"),
            ),
            ("main.js", include_str!("../plugins/import-review/main.js")),
            (
                "view.html",
                include_str!("../plugins/import-review/view.html"),
            ),
            ("view.js", include_str!("../plugins/import-review/view.js")),
        ],
    ),
    (
        "accounts-sidebar",
        &[
            (
                "manifest.json",
                include_str!("../plugins/accounts-sidebar/manifest.json"),
            ),
            (
                "index.html",
                include_str!("../plugins/accounts-sidebar/index.html"),
            ),
            (
                "sidebar.js",
                include_str!("../plugins/accounts-sidebar/sidebar.js"),
            ),
        ],
    ),
    (
        "register",
        &[
            (
                "manifest.json",
                include_str!("../plugins/register/manifest.json"),
            ),
            ("index.html", include_str!("../plugins/register/index.html")),
            (
                "register.js",
                include_str!("../plugins/register/register.js"),
            ),
        ],
    ),
    (
        "budget",
        &[
            (
                "manifest.json",
                include_str!("../plugins/budget/manifest.json"),
            ),
            ("main.js", include_str!("../plugins/budget/main.js")),
            ("amounts.sql", include_str!("../plugins/budget/amounts.sql")),
            ("months.sql", include_str!("../plugins/budget/months.sql")),
            (
                "accounts.sql",
                include_str!("../plugins/budget/accounts.sql"),
            ),
            (
                "postings.sql",
                include_str!("../plugins/budget/postings.sql"),
            ),
            (
                "crossings.sql",
                include_str!("../plugins/budget/crossings.sql"),
            ),
            ("index.html", include_str!("../plugins/budget/index.html")),
            ("budget.css", include_str!("../plugins/budget/budget.css")),
            ("budget.js", include_str!("../plugins/budget/budget.js")),
        ],
    ),
    (
        "investments",
        &[
            (
                "manifest.json",
                include_str!("../plugins/investments/manifest.json"),
            ),
            ("main.js", include_str!("../plugins/investments/main.js")),
            (
                "index.html",
                include_str!("../plugins/investments/index.html"),
            ),
            (
                "investments.css",
                include_str!("../plugins/investments/investments.css"),
            ),
            (
                "investments.js",
                include_str!("../plugins/investments/investments.js"),
            ),
        ],
    ),
    (
        "goals",
        &[
            (
                "manifest.json",
                include_str!("../plugins/goals/manifest.json"),
            ),
            ("main.js", include_str!("../plugins/goals/main.js")),
            ("amounts.sql", include_str!("../plugins/goals/amounts.sql")),
            ("index.html", include_str!("../plugins/goals/index.html")),
            ("goals.css", include_str!("../plugins/goals/goals.css")),
            ("goals.js", include_str!("../plugins/goals/goals.js")),
        ],
    ),
    (
        "spending-chart",
        &[
            (
                "manifest.json",
                include_str!("../plugins/spending-chart/manifest.json"),
            ),
            (
                "index.html",
                include_str!("../plugins/spending-chart/index.html"),
            ),
            (
                "chart.css",
                include_str!("../plugins/spending-chart/chart.css"),
            ),
            (
                "chart.js",
                include_str!("../plugins/spending-chart/chart.js"),
            ),
        ],
    ),
    (
        "journal",
        &[
            (
                "manifest.json",
                include_str!("../plugins/journal/manifest.json"),
            ),
            ("index.html", include_str!("../plugins/journal/index.html")),
            (
                "journal.css",
                include_str!("../plugins/journal/journal.css"),
            ),
            ("journal.js", include_str!("../plugins/journal/journal.js")),
        ],
    ),
    (
        "exchange-rates",
        &[
            (
                "manifest.json",
                include_str!("../plugins/exchange-rates/manifest.json"),
            ),
            (
                "index.html",
                include_str!("../plugins/exchange-rates/index.html"),
            ),
            (
                "rates.css",
                include_str!("../plugins/exchange-rates/rates.css"),
            ),
            (
                "rates.js",
                include_str!("../plugins/exchange-rates/rates.js"),
            ),
        ],
    ),
    (
        "transfer-matcher",
        &[
            (
                "manifest.json",
                include_str!("../plugins/transfer-matcher/manifest.json"),
            ),
            (
                "main.js",
                include_str!("../plugins/transfer-matcher/main.js"),
            ),
        ],
    ),
    (
        "conscious-spending-plan",
        &[(
            "manifest.json",
            include_str!("../plugins/conscious-spending-plan/manifest.json"),
        )],
    ),
    (
        "pay-yourself-first",
        &[(
            "manifest.json",
            include_str!("../plugins/pay-yourself-first/manifest.json"),
        )],
    ),
    (
        "fifty-thirty-twenty",
        &[(
            "manifest.json",
            include_str!("../plugins/fifty-thirty-twenty/manifest.json"),
        )],
    ),
];

/// Copy any default plugin whose folder is missing into `plugins_dir`. Existing
/// folders are never touched, so edits (and deletions of files) are kept.
/// Returns the folders created.
pub fn install_defaults(plugins_dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut created = Vec::new();
    for (id, files) in DEFAULT_PLUGINS {
        let dir = plugins_dir.join(id);
        if dir.exists() {
            continue;
        }
        std::fs::create_dir_all(&dir)?;
        for (name, contents) in *files {
            std::fs::write(dir.join(name), contents)?;
        }
        created.push(dir);
    }
    Ok(created)
}
