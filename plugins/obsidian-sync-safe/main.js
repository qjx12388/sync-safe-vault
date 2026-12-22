"use strict";

const { Notice, Plugin } = require("obsidian");

const PLUGIN_VERSION = "1.0.0";
const HEARTBEAT_PATH = ".obsidian/ssv-heartbeat.json";
const CONFLICTS_DIR = ".ssv-conflicts";
const CONFLICTS_DEEP_LINK = "sync-safe-vault://conflicts";
const HEARTBEAT_INTERVAL_MS = 30000;

function extractConflictId(folderPath) {
  const cleaned = String(folderPath || "").replace(/[\\/]+$/, "");
  const parts = cleaned.split(/[\\/]/);
  const leaf = parts[parts.length - 1] || "";
  return leaf.trim();
}

class SyncSafeVaultPlugin extends Plugin {
  async onload() {
    this.lastHeartbeatIso = null;
    this.conflictCount = 0;
    this.latestConflictId = null;

    this.statusBarEl = this.addStatusBarItem();
    this.statusBarEl.addClass("ssv-status-bar-item");
    this.statusBarEl.setText("SSV: …");
    this.statusBarEl.setAttr(
      "title",
      "SyncSafeVault local heartbeat & conflict monitor (zero network)"
    );
    this.statusBarEl.addEventListener("click", () => {
      if (this.conflictCount > 0) {
        this.openConflictsApp();
        return;
      }
      const hb = this.lastHeartbeatIso || "pending";
      new Notice(
        `SyncSafeVault — Conflicts: ${this.conflictCount} | Last heartbeat: ${hb}`
      );
    });

    this.addCommand({
      id: "ssv-write-heartbeat",
      name: "Write SyncSafeVault heartbeat now",
      callback: async () => {
        await this.tick();
        new Notice(
          `SyncSafeVault heartbeat written (${this.conflictCount} conflicts)`
        );
      },
    });

    this.addCommand({
      id: "ssv-check-conflicts",
      name: "Check SyncSafeVault conflicts",
      callback: async () => {
        const count = await this.countConflicts();
        this.conflictCount = count;
        this.renderStatus();
        new Notice(
          count > 0
            ? `SyncSafeVault: ${count} unresolved conflict(s) in ${CONFLICTS_DIR}/`
            : "SyncSafeVault: 0 unresolved conflicts"
        );
      },
    });

    this.addCommand({
      id: "ssv-open-conflicts",
      name: "Open SyncSafeVault conflict quarantine",
      callback: () => {
        this.openConflictsApp(this.latestConflictId);
      },
    });

    this.addCommand({
      id: "ssv-open-latest-conflict-merge",
      name: "Open latest conflict in SyncSafeVault 3-way merge",
      callback: async () => {
        const info = await this.scanConflicts();
        this.conflictCount = info.count;
        this.latestConflictId = info.latestId;
        this.renderStatus();
        this.openConflictsApp(info.latestId);
      },
    });

    await this.tick();
    this.registerInterval(
      window.setInterval(() => {
        void this.tick();
      }, HEARTBEAT_INTERVAL_MS)
    );
  }

  buildConflictDeepLink(conflictId) {
    if (conflictId) {
      return `${CONFLICTS_DEEP_LINK}/${encodeURIComponent(conflictId)}`;
    }
    return CONFLICTS_DEEP_LINK;
  }

  openConflictsApp(conflictId = null) {
    const link = this.buildConflictDeepLink(conflictId || this.latestConflictId);
    try {
      window.open(link);
      new Notice(
        `SyncSafeVault: opening conflict quarantine (${this.conflictCount} open)`
      );
    } catch (_err) {
      new Notice(
        `SyncSafeVault: ${this.conflictCount} conflict(s) in ${CONFLICTS_DIR}/ — launch ${link}`
      );
    }
  }

  async tick() {
    const info = await this.scanConflicts();
    this.conflictCount = info.count;
    this.latestConflictId = info.latestId;
    await this.writeHeartbeat();
    this.renderStatus();
  }

  async countConflicts() {
    const info = await this.scanConflicts();
    return info.count;
  }

  async scanConflicts() {
    try {
      const adapter = this.app.vault.adapter;
      const exists = await adapter.exists(CONFLICTS_DIR);
      if (!exists) {
        return { count: 0, latestId: null };
      }
      const listed = await adapter.list(CONFLICTS_DIR);
      const folders = Array.isArray(listed.folders) ? listed.folders.slice().sort() : [];
      const latestFolder = folders.length > 0 ? folders[folders.length - 1] : null;
      return {
        count: folders.length,
        latestId: latestFolder ? extractConflictId(latestFolder) : null,
      };
    } catch (_err) {
      return { count: 0, latestId: null };
    }
  }

  async writeHeartbeat() {
    try {
      const now = new Date();
      const iso = now.toISOString();
      const activeFile = this.app.workspace.getActiveFile();
      const payload = {
        plugin: "obsidian-sync-safe",
        version: PLUGIN_VERSION,
        ts: Math.floor(now.getTime() / 1000),
        iso,
        vault_name: this.app.vault.getName(),
        active_file: activeFile ? activeFile.path : null,
        open_conflicts: this.conflictCount,
      };
      await this.app.vault.adapter.write(
        HEARTBEAT_PATH,
        JSON.stringify(payload, null, 2) + "\n"
      );
      this.lastHeartbeatIso = iso;
    } catch (err) {
      console.error("[obsidian-sync-safe] failed to write heartbeat:", err);
    }
  }

  renderStatus() {
    if (!this.statusBarEl) {
      return;
    }
    if (this.conflictCount > 0) {
      const deepLink = this.buildConflictDeepLink(this.latestConflictId);
      this.statusBarEl.setText(
        `SSV: ${this.conflictCount} conflict${this.conflictCount === 1 ? "" : "s"}`
      );
      this.statusBarEl.setAttr(
        "title",
        `Unresolved conflicts in ${CONFLICTS_DIR}/ — click to open ${deepLink}`
      );
    } else {
      this.statusBarEl.setText("SSV: OK");
      this.statusBarEl.setAttr(
        "title",
        `Heartbeat OK (${this.lastHeartbeatIso || "pending"}) — 0 conflicts`
      );
    }
  }

  onunload() {
    this.statusBarEl = null;
  }
}

module.exports = SyncSafeVaultPlugin;
