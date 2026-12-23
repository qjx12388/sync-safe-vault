use crate::config::SsvConfig;
use crate::db::{add_watched_root, list_watched_roots, set_watched_root_enabled};
use crate::error::{Result, SsvError};
use crate::ipc_types::{AppRecipe, DetectedRecipe, WatchAddRequest, WatchedRoot};
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Returns all 13 curated app recipes across Notes, Office, Creative, Cloud Drives, and Custom.
pub fn list_recipes() -> Vec<AppRecipe> {
    vec![
        AppRecipe {
            id: "obsidian".to_string(),
            name: "Obsidian Vault".to_string(),
            category: "notes".to_string(),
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
            linux_candidate_paths: vec!["Documents/Obsidian".to_string()],
            macos_app_bundles: vec!["Obsidian.app".to_string()],
            windows_executables: vec!["Obsidian/Obsidian.exe".to_string()],
            linux_binaries: vec!["obsidian".to_string()],
            description: "Markdown knowledge vaults discovered from obsidian.json and default folders.".to_string(),
        },
        AppRecipe {
            id: "wps-office".to_string(),
            name: "WPS Office Recovery & Drafts".to_string(),
            category: "office".to_string(),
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
            linux_candidate_paths: vec![".local/share/Kingsoft/office6/backup".to_string()],
            macos_app_bundles: vec!["wpsoffice.app".to_string()],
            windows_executables: vec!["Kingsoft/WPS Office/ksolaunch.exe".to_string()],
            linux_binaries: vec!["wps".to_string()],
            description: "Protects WPS Office local backup & draft folders against mid-edit crashes.".to_string(),
        },
        AppRecipe {
            id: "capcut-cn".to_string(),
            name: "CapCut CN / 剪映专业版".to_string(),
            category: "creative".to_string(),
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
                "Movies/CapCut/User Data/Projects/com.lveditor.draft".to_string(),
            ],
            windows_candidate_paths: vec![
                "AppData/Local/JianyingPro/User Data/Projects/com.lveditor.draft".to_string(),
                "AppData/Local/CapCut/User Data/Projects/com.lveditor.draft".to_string(),
            ],
            linux_candidate_paths: vec![],
            macos_app_bundles: vec!["VideoFusion-macOS.app".to_string(), "CapCut.app".to_string()],
            windows_executables: vec!["JianyingPro/JianyingPro.exe".to_string(), "CapCut/CapCut.exe".to_string()],
            linux_binaries: vec![],
            description: "Protects JianyingPro/CapCut desktop draft_content.json timelines & subtitles.".to_string(),
        },
        AppRecipe {
            id: "ms-office".to_string(),
            name: "Microsoft Office AutoRecovery".to_string(),
            category: "office".to_string(),
            profile: "office".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec!["~$*".to_string(), "*.tmp".to_string(), ".DS_Store".to_string()],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Library/Containers/com.microsoft.Word/Data/Library/Preferences/AutoRecovery".to_string(),
                "Library/Containers/com.microsoft.Excel/Data/Library/Application Support/Microsoft".to_string(),
                "Library/Containers/com.microsoft.Powerpoint/Data/Library/Preferences/AutoRecovery".to_string(),
            ],
            windows_candidate_paths: vec![
                "AppData/Roaming/Microsoft/Word".to_string(),
                "AppData/Roaming/Microsoft/Excel".to_string(),
            ],
            linux_candidate_paths: vec![],
            macos_app_bundles: vec![
                "Microsoft Word.app".to_string(),
                "Microsoft Excel.app".to_string(),
                "Microsoft PowerPoint.app".to_string(),
            ],
            windows_executables: vec!["Microsoft Office/root/Office16/WINWORD.EXE".to_string()],
            linux_binaries: vec![],
            description: "Safeguards Word, Excel, and PowerPoint AutoRecovery folders locally.".to_string(),
        },
        AppRecipe {
            id: "notion-local".to_string(),
            name: "Notion Local Exports".to_string(),
            category: "notes".to_string(),
            profile: "generic".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec!["**/Cache/**".to_string(), "**/GPUCache/**".to_string(), "*.tmp".to_string()],
            disconnect_threshold_sec: 3600,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Documents/Notion Exports".to_string(),
                "Documents/Notion".to_string(),
                "Library/Application Support/Notion".to_string(),
            ],
            windows_candidate_paths: vec![
                "Documents/Notion Exports".to_string(),
                "AppData/Roaming/Notion".to_string(),
            ],
            linux_candidate_paths: vec!["Documents/Notion Exports".to_string()],
            macos_app_bundles: vec!["Notion.app".to_string()],
            windows_executables: vec!["Notion/Notion.exe".to_string()],
            linux_binaries: vec!["notion-app".to_string()],
            description: "Snapshots local Notion Markdown/CSV export archives and workspace cache.".to_string(),
        },
        AppRecipe {
            id: "logseq".to_string(),
            name: "Logseq Graph".to_string(),
            category: "notes".to_string(),
            profile: "obsidian".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec!["logseq/bak/**".to_string(), "logseq/.recycle/**".to_string(), ".DS_Store".to_string()],
            disconnect_threshold_sec: 900,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Documents/Logseq".to_string(),
                ".logseq/graphs".to_string(),
            ],
            windows_candidate_paths: vec!["Documents/Logseq".to_string()],
            linux_candidate_paths: vec!["Documents/Logseq".to_string(), ".logseq/graphs".to_string()],
            macos_app_bundles: vec!["Logseq.app".to_string()],
            windows_executables: vec!["Logseq/Logseq.exe".to_string()],
            linux_binaries: vec!["logseq".to_string()],
            description: "Protects local-first Logseq journals, pages, and graph assets.".to_string(),
        },
        AppRecipe {
            id: "typora".to_string(),
            name: "Typora Markdown".to_string(),
            category: "notes".to_string(),
            profile: "generic".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec!["*.tmp".to_string(), ".DS_Store".to_string()],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Documents/Typora".to_string(),
                "Documents/Notes".to_string(),
            ],
            windows_candidate_paths: vec!["Documents/Typora".to_string(), "Documents/Notes".to_string()],
            linux_candidate_paths: vec!["Documents/Typora".to_string(), "Documents/Notes".to_string()],
            macos_app_bundles: vec!["Typora.app".to_string()],
            windows_executables: vec!["Typora/Typora.exe".to_string()],
            linux_binaries: vec!["typora".to_string()],
            description: "Versions Markdown documents and draft folders edited with Typora.".to_string(),
        },
        AppRecipe {
            id: "blender".to_string(),
            name: "Blender Projects & Autosaves".to_string(),
            category: "creative".to_string(),
            profile: "creative".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec!["*.blend1".to_string(), "**/cache/**".to_string(), "**/renders/**".to_string()],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec![
                "Documents/Blender".to_string(),
                "Library/Application Support/Blender".to_string(),
            ],
            windows_candidate_paths: vec![
                "Documents/Blender".to_string(),
                "AppData/Roaming/Blender Foundation/Blender".to_string(),
            ],
            linux_candidate_paths: vec!["Documents/Blender".to_string(), ".config/blender".to_string()],
            macos_app_bundles: vec!["Blender.app".to_string()],
            windows_executables: vec!["Blender Foundation/Blender/blender.exe".to_string()],
            linux_binaries: vec!["blender".to_string()],
            description: "Snapshots .blend project files and local Blender configuration/autosaves.".to_string(),
        },
        AppRecipe {
            id: "icloud-drive".to_string(),
            name: "iCloud Drive".to_string(),
            category: "cloud_drive".to_string(),
            profile: "generic".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec![".DS_Store".to_string(), "*.icloud".to_string(), "*.tmp".to_string()],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec!["Library/Mobile Documents/com~apple~CloudDocs".to_string()],
            windows_candidate_paths: vec!["iCloudDrive".to_string()],
            linux_candidate_paths: vec![],
            macos_app_bundles: vec![],
            windows_executables: vec![],
            linux_binaries: vec![],
            description: "Guards synced iCloud Drive documents against eviction glitches and mass deletes.".to_string(),
        },
        AppRecipe {
            id: "google-drive".to_string(),
            name: "Google Drive".to_string(),
            category: "cloud_drive".to_string(),
            profile: "generic".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec![".tmp.drivedownload/**".to_string(), ".tmp.driveupload/**".to_string(), ".DS_Store".to_string()],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec!["Google Drive".to_string()],
            windows_candidate_paths: vec!["Google Drive".to_string()],
            linux_candidate_paths: vec!["Google Drive".to_string()],
            macos_app_bundles: vec!["Google Drive.app".to_string()],
            windows_executables: vec!["Google/Drive File Stream/GoogleDriveFS.exe".to_string()],
            linux_binaries: vec![],
            description: "Monitors local CloudStorage/GoogleDrive-* mounts for sync conflicts and deletions.".to_string(),
        },
        AppRecipe {
            id: "onedrive".to_string(),
            name: "OneDrive".to_string(),
            category: "cloud_drive".to_string(),
            profile: "generic".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec!["*.tmp".to_string(), ".849C9593-D756-4E56-8D6E-42412F2A707B".to_string()],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec!["OneDrive".to_string()],
            windows_candidate_paths: vec!["OneDrive".to_string()],
            linux_candidate_paths: vec!["OneDrive".to_string()],
            macos_app_bundles: vec!["OneDrive.app".to_string()],
            windows_executables: vec!["Microsoft OneDrive/OneDrive.exe".to_string()],
            linux_binaries: vec!["onedrive".to_string()],
            description: "Snapshots local OneDrive synced folders and detects silent sync pauses.".to_string(),
        },
        AppRecipe {
            id: "dropbox".to_string(),
            name: "Dropbox".to_string(),
            category: "cloud_drive".to_string(),
            profile: "generic".to_string(),
            heartbeat_glob: None,
            ignore_globs: vec![".dropbox.cache/**".to_string(), ".DS_Store".to_string()],
            disconnect_threshold_sec: 1800,
            include_large_media: false,
            macos_candidate_paths: vec!["Dropbox".to_string(), "Library/CloudStorage/Dropbox".to_string()],
            windows_candidate_paths: vec!["Dropbox".to_string()],
            linux_candidate_paths: vec!["Dropbox".to_string()],
            macos_app_bundles: vec!["Dropbox.app".to_string()],
            windows_executables: vec!["Dropbox/Client/Dropbox.exe".to_string()],
            linux_binaries: vec!["dropbox".to_string()],
            description: "Protects local Dropbox folders from accidental deletes and conflict overwrites.".to_string(),
        },
        AppRecipe {
            id: "scan-folder".to_string(),
            name: "Scanned PDF & Document Landing Folder".to_string(),
            category: "custom".to_string(),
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
            linux_candidate_paths: vec!["Documents/Scans".to_string()],
            macos_app_bundles: vec![],
            windows_executables: vec![],
            linux_binaries: vec![],
            description: "Snapshots multi-page scanned PDFs and receipts immediately upon landing.".to_string(),
        },
    ]
}

pub fn find_recipe(recipe_id: &str) -> Result<AppRecipe> {
    list_recipes()
        .into_iter()
        .find(|r| r.id == recipe_id)
        .ok_or_else(|| SsvError::NotFound(format!("unknown recipe '{recipe_id}'")))
}

fn normalize_path_key(p: &str) -> String {
    let pb = PathBuf::from(p);
    pb.canonicalize()
        .unwrap_or(pb)
        .to_string_lossy()
        .trim_end_matches(['/', '\\'])
        .to_string()
}

fn parse_obsidian_json_vaults(home: &Path, os: &str) -> Vec<String> {
    let cfg_candidates: Vec<PathBuf> = match os {
        "windows" => vec![home.join("AppData/Roaming/obsidian/obsidian.json")],
        "linux" => vec![home.join(".config/obsidian/obsidian.json")],
        _ => vec![home.join("Library/Application Support/obsidian/obsidian.json")],
    };
    let mut out = Vec::new();
    for cfg in cfg_candidates {
        let Ok(raw) = fs::read_to_string(cfg) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if let Some(vaults) = val.get("vaults").and_then(|v| v.as_object()) {
            for entry in vaults.values() {
                if let Some(vp) = entry.get("path").and_then(|v| v.as_str()) {
                    let p = PathBuf::from(vp);
                    if p.is_dir() {
                        out.push(p.to_string_lossy().to_string());
                    }
                }
            }
        }
    }
    out
}

fn scan_cloud_storage_prefix(home: &Path, prefix: &str) -> Vec<String> {
    let cs = home.join("Library/CloudStorage");
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(cs) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let p = e.path();
            if name.starts_with(prefix) && p.is_dir() {
                out.push(p.to_string_lossy().to_string());
            }
        }
    }
    out
}

fn detect_app_bundle(recipe: &AppRecipe, home: &Path, apps_dir: Option<&Path>, os: &str) -> Option<String> {
    if os == "macos" {
        let dirs: Vec<PathBuf> = match apps_dir {
            Some(d) => vec![d.to_path_buf(), home.join("Applications")],
            None => vec![PathBuf::from("/Applications"), home.join("Applications")],
        };
        for bundle in &recipe.macos_app_bundles {
            for d in &dirs {
                let p = d.join(bundle);
                if p.is_dir() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
    } else if os == "windows" {
        let mut bases = vec![home.join("AppData/Local/Programs"), home.join("AppData/Local")];
        if let Some(d) = apps_dir {
            bases.insert(0, d.to_path_buf());
        }
        for exe in &recipe.windows_executables {
            for b in &bases {
                let p = b.join(exe);
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
    } else {
        for bin in &recipe.linux_binaries {
            for dir in ["/usr/bin", "/usr/local/bin"] {
                let p = PathBuf::from(dir).join(bin);
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
    }
    None
}

/// Auto-detects installed app bundles and draft/vault paths on the current OS.
pub fn detect_recipes() -> Vec<DetectedRecipe> {
    detect_recipes_with_watched(&[])
}

/// Auto-detects local apps and links each candidate path against currently watched roots.
pub fn detect_recipes_with_watched(watched: &[WatchedRoot]) -> Vec<DetectedRecipe> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let apps = if std::env::consts::OS == "macos" {
        Some(Path::new("/Applications"))
    } else {
        None
    };
    detect_recipes_with_env(&home, apps, std::env::consts::OS, watched)
}

/// Backward-compatible deterministic detector parameterized by home directory and OS name.
pub fn detect_recipes_with_home(home: &Path, os: &str) -> Vec<DetectedRecipe> {
    detect_recipes_with_env(home, None, os, &[])
}

/// Fully deterministic recipe detector parameterized by home, apps dir, OS, and watched roots.
pub fn detect_recipes_with_env(
    home: &Path,
    apps_dir: Option<&Path>,
    os: &str,
    watched: &[WatchedRoot],
) -> Vec<DetectedRecipe> {
    let mut results: Vec<DetectedRecipe> = list_recipes()
        .into_iter()
        .map(|recipe| {
            let candidates = match os {
                "windows" => &recipe.windows_candidate_paths,
                "linux" => &recipe.linux_candidate_paths,
                _ => &recipe.macos_candidate_paths,
            };
            let mut detected_paths = Vec::new();
            if recipe.id == "obsidian" {
                detected_paths.extend(parse_obsidian_json_vaults(home, os));
            }
            if os == "macos" && recipe.id == "google-drive" {
                detected_paths.extend(scan_cloud_storage_prefix(home, "GoogleDrive"));
            }
            if os == "macos" && recipe.id == "onedrive" {
                detected_paths.extend(scan_cloud_storage_prefix(home, "OneDrive"));
            }
            for rel in candidates {
                let p = home.join(rel);
                if p.is_dir() {
                    if recipe.id == "obsidian" {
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

            let app_bundle_path = detect_app_bundle(&recipe, home, apps_dir, os);
            let app_installed = app_bundle_path.is_some() || !detected_paths.is_empty();

            let mut enabled_root_ids = Vec::new();
            let mut enabled_paths = Vec::new();
            let mut disabled_root_ids = Vec::new();
            let mut disabled_paths = Vec::new();

            let det_keys: Vec<String> = detected_paths.iter().map(|d| normalize_path_key(d)).collect();
            for wr in watched {
                let wk = normalize_path_key(&wr.path);
                let matched_path = det_keys.iter().any(|k| k == &wk);
                let matched_obsidian_profile = recipe.id == "obsidian" && wr.profile == "obsidian";
                if matched_path || (matched_obsidian_profile && detected_paths.is_empty()) {
                    if wr.enabled {
                        enabled_root_ids.push(wr.id.clone());
                        enabled_paths.push(wr.path.clone());
                    } else {
                        disabled_root_ids.push(wr.id.clone());
                        disabled_paths.push(wr.path.clone());
                    }
                }
            }

            DetectedRecipe {
                recipe_id: recipe.id,
                name: recipe.name,
                category: recipe.category,
                profile: recipe.profile,
                description: recipe.description,
                app_installed,
                app_bundle_path,
                detected_paths,
                enabled_root_ids,
                enabled_paths,
                disabled_root_ids,
                disabled_paths,
                heartbeat_glob: recipe.heartbeat_glob,
                ignore_globs: recipe.ignore_globs,
            }
        })
        .collect();

    results.sort_by_key(|r| {
        let rank = if !r.enabled_root_ids.is_empty() {
            0
        } else if r.app_installed && !r.detected_paths.is_empty() {
            1
        } else if r.app_installed {
            2
        } else {
            3
        };
        (rank, r.name.clone())
    });
    results
}

/// Applies a curated recipe to a watched root (re-enabling cleanly if already registered).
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

    // Re-enable cleanly if this exact path is already registered in watched_roots.
    let target_key = normalize_path_key(&target_path);
    if let Some(existing) = list_watched_roots(conn)?
        .into_iter()
        .find(|w| normalize_path_key(&w.path) == target_key)
    {
        return set_watched_root_enabled(conn, &existing.id, true);
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_include_all_13_and_parse_obsidian_json_and_cloudstorage() {
        let recipes = list_recipes();
        assert_eq!(recipes.len(), 13);

        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let apps = home.join("Apps");
        fs::create_dir_all(apps.join("Obsidian.app")).unwrap();
        fs::create_dir_all(apps.join("Google Drive.app")).unwrap();

        let custom_vault = home.join("MyCustomVault");
        fs::create_dir_all(custom_vault.join(".obsidian")).unwrap();
        let obs_cfg_dir = home.join("Library/Application Support/obsidian");
        fs::create_dir_all(&obs_cfg_dir).unwrap();
        fs::write(
            obs_cfg_dir.join("obsidian.json"),
            serde_json::json!({
                "vaults": {
                    "abc": { "path": custom_vault.to_string_lossy() }
                }
            })
            .to_string(),
        )
        .unwrap();

        let gdrive = home.join("Library/CloudStorage/GoogleDrive-user@example.com");
        fs::create_dir_all(&gdrive).unwrap();

        let watched = vec![WatchedRoot {
            id: "w_1".to_string(),
            path: custom_vault.to_string_lossy().to_string(),
            profile: "obsidian".to_string(),
            heartbeat_glob: None,
            disconnect_threshold_sec: 900,
            burst_delete_count: 50,
            burst_window_sec: 10,
            quota_bytes: 1024 * 1024 * 1024,
            max_single_file_bytes: 0,
            include_large_media: false,
            enabled: true,
            last_health_state: "healthy".to_string(),
            last_heartbeat_at: None,
        }];

        let det = detect_recipes_with_env(home, Some(&apps), "macos", &watched);
        let obs = det.iter().find(|d| d.recipe_id == "obsidian").unwrap();
        assert!(obs.app_installed);
        assert!(obs.detected_paths.iter().any(|p| p.contains("MyCustomVault")));
        assert_eq!(obs.enabled_root_ids, vec!["w_1".to_string()]);

        let gd = det.iter().find(|d| d.recipe_id == "google-drive").unwrap();
        assert!(gd.app_installed);
        assert!(gd.detected_paths.iter().any(|p| p.contains("GoogleDrive-user@example.com")));
    }
}
