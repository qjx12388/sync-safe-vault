use crate::config::SsvConfig;
use crate::db::add_watched_root;
use crate::error::{Result, SsvError};
use crate::ipc_types::{AppRecipe, DetectedRecipe, WatchAddRequest, WatchedRoot};
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

/// Returns all curated v0.2 app recipes (`FR-10c`).
pub fn list_recipes() -> Vec<AppRecipe> {
    vec![
        AppRecipe {
            id: "obsidian".to_string(),
            name: "Obsidian Vault".to_string(),
            profile: "obsidian".to_string(),
            heartbeat_glob: Some(".obsidian/ssv-heartbeat.json".to_string()),
            ignore_globs: vec![
                ".obsidian/workspace*.json".to_string(),
                ".obsidian/cache/**".to_string(),
                ".trash/**".to_string(),
            ],
            disconnect_threshold_sec: 900,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Library/Mobile Documents/iCloud~md~obsidian/Documents".to_string(),
                "Documents/Obsidian".to_string(),
            ],
            windows_candidate_paths: vec![
                "Documents/Obsidian".to_string(),
                "OneDrive/Documents/Obsidian".to_string(),
            ],
            description: "Markdown knowledge vault with companion plugin heartbeat & conflict quarantine.".to_string(),
        },
        AppRecipe {
            id: "capcut-cn".to_string(),
            name: "CapCut CN / 剪映专业版".to_string(),
            profile: "creative".to_string(),
            heartbeat_glob: Some("*/draft_content.json".to_string()),
            ignore_globs: vec![
                "**/Cache/**".to_string(),
                "**/cache/**".to_string(),
                "**/tmp/**".to_string(),
                "*.bak".to_string(),
            ],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Movies/JianyingPro/User Data/Projects/com.lveditor.draft".to_string(),
                "Library/Containers/com.lemon.lvpro/Data/Movies/JianyingPro/User Data/Projects/com.lveditor.draft".to_string(),
            ],
            windows_candidate_paths: vec![
                "AppData/Local/JianyingPro/User Data/Projects/com.lveditor.draft".to_string(),
                "AppData/Local/CapCut/User Data/Projects/com.lveditor.draft".to_string(),
            ],
            description: "Protects JianyingPro/CapCut desktop draft_content.json timelines & subtitles (large raw video opt-in).".to_string(),
        },
        AppRecipe {
            id: "wps-office".to_string(),
            name: "WPS Office Recovery & Drafts".to_string(),
            profile: "office".to_string(),
            heartbeat_glob: Some("*.backup".to_string()),
            ignore_globs: vec![
                "~$*".to_string(),
                "*.tmp".to_string(),
                "*.~*".to_string(),
                "**/log/**".to_string(),
            ],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Library/Containers/com.kingsoft.wpsoffice.mac/Data/Library/Application Support/Kingsoft/office6/backup".to_string(),
                "Documents/WPS".to_string(),
            ],
            windows_candidate_paths: vec![
                "AppData/Roaming/kingsoft/office6/backup".to_string(),
                "Documents/WPS Cloud Files".to_string(),
            ],
            description: "Protects WPS Office local backup & draft folders against mid-edit crashes.".to_string(),
        },
        AppRecipe {
            id: "scan-folder".to_string(),
            name: "Scanned PDF & Document Landing Folder".to_string(),
            profile: "creative".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec![
                "*.tmp".to_string(),
                "*.part".to_string(),
                "*.crdownload".to_string(),
                ".DS_Store".to_string(),
            ],
            disconnect_threshold_sec: 3600,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Documents/Scans".to_string(),
                "Desktop/Scans".to_string(),
                "Library/Mobile Documents/com~apple~CloudDocs/Scans".to_string(),
            ],
            windows_candidate_paths: vec![
                "Documents/Scans".to_string(),
                "Pictures/Scans".to_string(),
                "OneDrive/Documents/Scans".to_string(),
            ],
            description: "Snapshots multi-page scanned PDFs and receipts immediately upon landing.".to_string(),
        },
    ]
}

pub fn find_recipe(recipe_id: &str) -> Result<AppRecipe> {
    list_recipes()
        .into_iter()
        .find(|r| r.id == recipe_id)
        .ok_or_else(|| {
            SsvError::NotFound(format!(
                "unknown recipe '{recipe_id}' (expected obsidian|capcut-cn|wps-office|scan-folder)"
            ))
        })
}

/// Auto-detects installed app draft/vault paths on the current OS using `$HOME` / `%USERPROFILE%`.
pub fn detect_recipes() -> Vec<DetectedRecipe> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    detect_recipes_with_home(&home, std::env::consts::OS)
}

/// Deterministic recipe path detector parameterized by home directory and OS name (for tests).
pub fn detect_recipes_with_home(home: &Path, os: &str) -> Vec<DetectedRecipe> {
    list_recipes()
        .into_iter()
        .map(|recipe| {
            let candidates = if os == "windows" {
                &recipe.windows_candidate_paths
            } else {
                &recipe.macos_candidate_paths
            };
            let mut detected_paths = Vec::new();
            for rel in candidates {
                let p = home.join(rel);
                if p.is_dir() {
                    if recipe.id == "obsidian" {
                        // Prefer nested vaults containing `.obsidian/`, or keep container dir if it is itself a vault.
                        if p.join(".obsidian").is_dir() {
                            detected_paths.push(p.to_string_lossy().to_string());
                        } else if let Ok(entries) = fs::read_dir(&p) {
                            let mut found_child = false;
                            for e in entries.flatten() {
                                let child = e.path();
                                if child.is_dir() && child.join(".obsidian").is_dir() {
                                    detected_paths.push(child.to_string_lossy().to_string());
                                    found_child = true;
                                }
                            }
                            if !found_child {
                                detected_paths.push(p.to_string_lossy().to_string());
                            }
                        }
                    } else {
                        detected_paths.push(p.to_string_lossy().to_string());
                    }
                }
            }
            detected_paths.sort();
            detected_paths.dedup();
            DetectedRecipe {
                recipe_id: recipe.id,
                name: recipe.name,
                profile: recipe.profile,
                detected_paths,
                heartbeat_glob: recipe.heartbeat_glob,
                ignore_globs: recipe.ignore_globs,
            }
        })
        .collect()
}

/// Applies a curated recipe to a watched root (either explicit `override_path` or first
/// auto-detected directory under `home`). Saves recipe ignore presets into `config.toml`.
pub fn apply_recipe_with_home(
    conn: &Connection,
    cfg: &mut SsvConfig,
    config_file: &Path,
    recipe_id: &str,
    override_path: Option<&str>,
    home: &Path,
    os: &str,
) -> Result<WatchedRoot> {
    let recipe = find_recipe(recipe_id)?;
    let target_path = if let Some(p) = override_path.filter(|s| !s.trim().is_empty()) {
        p.to_string()
    } else {
        let detected = detect_recipes_with_home(home, os)
            .into_iter()
            .find(|d| d.recipe_id == recipe.id)
            .and_then(|d| d.detected_paths.into_iter().next());
        detected.ok_or_else(|| {
            SsvError::NotFound(format!(
                "no default path detected for recipe '{recipe_id}'; pass --path <dir>"
            ))
        })?
    };

    let req = WatchAddRequest {
        path: target_path,
        profile: recipe.profile,
        heartbeat_glob: recipe.heartbeat_glob,
        ignore_globs: Some(recipe.ignore_globs.clone()),
        disconnect_threshold_sec: Some(recipe.disconnect_threshold_sec),
        burst_delete_count: None,
        burst_window_sec: None,
        quota_bytes: None,
        max_single_file_bytes: Some(0),
        include_large_media: Some(recipe.include_large_media),
    };
    let added = add_watched_root(conn, &req)?;
    cfg.per_root_ignores
        .insert(added.id.clone(), recipe.ignore_globs);
    cfg.save(config_file)?;
    Ok(added)
}

pub fn apply_recipe(
    conn: &Connection,
    cfg: &mut SsvConfig,
    config_file: &Path,
    recipe_id: &str,
    override_path: Option<&str>,
) -> Result<WatchedRoot> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    apply_recipe_with_home(
        conn,
        cfg,
        config_file,
        recipe_id,
        override_path,
        &home,
        std::env::consts::OS,
    )
}
