use std::path::{Path, PathBuf};

/// Mods that ship with Nestegg: (id, [(file name, contents)]).
pub const DEFAULT_MODS: &[(&str, &[(&str, &str)])] = &[
    (
        "generic-csv",
        &[
            ("manifest.json", include_str!("../../../mods/generic-csv/manifest.json")),
            ("main.js", include_str!("../../../mods/generic-csv/main.js")),
        ],
    ),
    (
        "history-classifier",
        &[
            ("manifest.json", include_str!("../../../mods/history-classifier/manifest.json")),
            ("main.js", include_str!("../../../mods/history-classifier/main.js")),
        ],
    ),
    (
        "import-review",
        &[
            ("manifest.json", include_str!("../../../mods/import-review/manifest.json")),
            ("main.js", include_str!("../../../mods/import-review/main.js")),
            ("view.html", include_str!("../../../mods/import-review/view.html")),
            ("view.js", include_str!("../../../mods/import-review/view.js")),
        ],
    ),
    (
        "accounts-sidebar",
        &[
            ("manifest.json", include_str!("../../../mods/accounts-sidebar/manifest.json")),
            ("index.html", include_str!("../../../mods/accounts-sidebar/index.html")),
            ("sidebar.js", include_str!("../../../mods/accounts-sidebar/sidebar.js")),
        ],
    ),
    (
        "register",
        &[
            ("manifest.json", include_str!("../../../mods/register/manifest.json")),
            ("index.html", include_str!("../../../mods/register/index.html")),
            ("register.js", include_str!("../../../mods/register/register.js")),
        ],
    ),
    (
        "budget",
        &[
            ("manifest.json", include_str!("../../../mods/budget/manifest.json")),
            ("main.js", include_str!("../../../mods/budget/main.js")),
            ("amounts.sql", include_str!("../../../mods/budget/amounts.sql")),
            ("index.html", include_str!("../../../mods/budget/index.html")),
            ("budget.css", include_str!("../../../mods/budget/budget.css")),
            ("budget.js", include_str!("../../../mods/budget/budget.js")),
        ],
    ),
    (
        "spending-chart",
        &[
            ("manifest.json", include_str!("../../../mods/spending-chart/manifest.json")),
            ("index.html", include_str!("../../../mods/spending-chart/index.html")),
            ("chart.css", include_str!("../../../mods/spending-chart/chart.css")),
            ("chart.js", include_str!("../../../mods/spending-chart/chart.js")),
        ],
    ),
];

/// Copy any default mod whose folder is missing into `mods_dir`. Existing
/// folders are never touched, so edits (and deletions of files) are kept.
/// Returns the folders created.
pub fn install_defaults(mods_dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut created = Vec::new();
    for (id, files) in DEFAULT_MODS {
        let dir = mods_dir.join(id);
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
