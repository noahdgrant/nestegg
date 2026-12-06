use std::path::{Path, PathBuf};

/// Plugins that ship with Nestegg: (id, [(file name, contents)]).
pub const DEFAULT_PLUGINS: &[(&str, &[(&str, &str)])] = &[
    (
        "generic-csv",
        &[
            (
                "manifest.json",
                include_str!("../../../plugins/generic-csv/manifest.json"),
            ),
            (
                "main.js",
                include_str!("../../../plugins/generic-csv/main.js"),
            ),
        ],
    ),
    (
        "history-classifier",
        &[
            (
                "manifest.json",
                include_str!("../../../plugins/history-classifier/manifest.json"),
            ),
            (
                "main.js",
                include_str!("../../../plugins/history-classifier/main.js"),
            ),
        ],
    ),
    (
        "import-review",
        &[
            (
                "manifest.json",
                include_str!("../../../plugins/import-review/manifest.json"),
            ),
            (
                "main.js",
                include_str!("../../../plugins/import-review/main.js"),
            ),
            (
                "view.html",
                include_str!("../../../plugins/import-review/view.html"),
            ),
            (
                "view.js",
                include_str!("../../../plugins/import-review/view.js"),
            ),
        ],
    ),
    (
        "accounts-sidebar",
        &[
            (
                "manifest.json",
                include_str!("../../../plugins/accounts-sidebar/manifest.json"),
            ),
            (
                "index.html",
                include_str!("../../../plugins/accounts-sidebar/index.html"),
            ),
            (
                "sidebar.js",
                include_str!("../../../plugins/accounts-sidebar/sidebar.js"),
            ),
        ],
    ),
    (
        "register",
        &[
            (
                "manifest.json",
                include_str!("../../../plugins/register/manifest.json"),
            ),
            (
                "index.html",
                include_str!("../../../plugins/register/index.html"),
            ),
            (
                "register.js",
                include_str!("../../../plugins/register/register.js"),
            ),
        ],
    ),
    (
        "budget",
        &[
            (
                "manifest.json",
                include_str!("../../../plugins/budget/manifest.json"),
            ),
            ("main.js", include_str!("../../../plugins/budget/main.js")),
            (
                "amounts.sql",
                include_str!("../../../plugins/budget/amounts.sql"),
            ),
            (
                "index.html",
                include_str!("../../../plugins/budget/index.html"),
            ),
            (
                "budget.css",
                include_str!("../../../plugins/budget/budget.css"),
            ),
            (
                "budget.js",
                include_str!("../../../plugins/budget/budget.js"),
            ),
        ],
    ),
    (
        "spending-chart",
        &[
            (
                "manifest.json",
                include_str!("../../../plugins/spending-chart/manifest.json"),
            ),
            (
                "index.html",
                include_str!("../../../plugins/spending-chart/index.html"),
            ),
            (
                "chart.css",
                include_str!("../../../plugins/spending-chart/chart.css"),
            ),
            (
                "chart.js",
                include_str!("../../../plugins/spending-chart/chart.js"),
            ),
        ],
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
