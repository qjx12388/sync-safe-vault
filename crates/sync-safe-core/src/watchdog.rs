use crate::config::now_ns;
use crate::db::{get_watched_root, is_root_snoozed, latest_snapshot};
use crate::error::Result;
use crate::health::ProbeSample;
use crate::ipc_types::AlertRecord;
use crate::snapshot::pin_snapshot;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, VecDeque};

pub const ALERT_COOLDOWN_NS: i64 = 30 * 1_000_000_000;
pub const DEFAULT_OVERWRITE_BURST_COUNT: usize = 20;
pub const DEFAULT_DEHYDRATION_BURST_COUNT: usize = 50;

#[derive(Debug, Default)]
pub struct WatchdogState {
    deletes: HashMap<String, VecDeque<i64>>,
    overwrites: HashMap<String, VecDeque<i64>>,
    dehydrations: HashMap<String, VecDeque<i64>>,
    last_wake_sec: Option<i64>,
    last_tick_sec: Option<i64>,
}

impl WatchdogState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Detects OS sleep/wake clock jumps (> 2x probe interval) and suppresses
    /// disconnect alerts during the configurable grace period (default 90s).
    pub fn check_sleep_wake_grace(
        &mut self,
        now_sec: i64,
        probe_interval_sec: i64,
        sleep_grace_sec: i64,
    ) -> bool {
        if let Some(prev) = self.last_tick_sec {
            let gap = now_sec - prev;
            if gap > (probe_interval_sec * 3).max(60) {
                self.last_wake_sec = Some(now_sec);
            }
        }
        self.last_tick_sec = Some(now_sec);
        if let Some(wake) = self.last_wake_sec {
            if now_sec - wake < sleep_grace_sec {
                return true;
            }
        }
        false
    }

    pub fn record_delete(
        &mut self,
        conn: &Connection,
        root_id: &str,
        ts_ns: i64,
    ) -> Result<Option<AlertRecord>> {
        let root = get_watched_root(conn, root_id)?;
        let window_ns = root.burst_window_sec.max(1) * 1_000_000_000;
        let threshold = root.burst_delete_count.max(1) as usize;
        let q = self.deletes.entry(root.id.clone()).or_default();
        q.push_back(ts_ns);
        while let Some(&front) = q.front() {
            if ts_ns - front > window_ns {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= threshold {
            if is_root_snoozed(conn, &root.id, ts_ns)? {
                return Ok(None);
            }
            return Ok(Some(emit_coalesced_alert_with_autopin(
                conn,
                &root.id,
                "mass_delete",
                "red",
                q.len() as i64,
                ts_ns,
            )?));
        }
        Ok(None)
    }

    pub fn record_overwrite_truncation(
        &mut self,
        conn: &Connection,
        root_id: &str,
        prev_size: u64,
        new_size: u64,
        ts_ns: i64,
    ) -> Result<Option<AlertRecord>> {
        let severe_drop = new_size == 0 && prev_size > 0
            || (prev_size > 100 && new_size.saturating_mul(10) < prev_size);
        if !severe_drop {
            return Ok(None);
        }
        let root = get_watched_root(conn, root_id)?;
        let window_ns = root.burst_window_sec.max(1) * 1_000_000_000;
        let q = self.overwrites.entry(root.id.clone()).or_default();
        q.push_back(ts_ns);
        while let Some(&front) = q.front() {
            if ts_ns - front > window_ns {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= DEFAULT_OVERWRITE_BURST_COUNT {
            if is_root_snoozed(conn, &root.id, ts_ns)? {
                return Ok(None);
            }
            return Ok(Some(emit_coalesced_alert_with_autopin(
                conn,
                &root.id,
                "mass_overwrite",
                "red",
                q.len() as i64,
                ts_ns,
            )?));
        }
        Ok(None)
    }

    pub fn record_dehydration(
        &mut self,
        conn: &Connection,
        root_id: &str,
        ts_ns: i64,
    ) -> Result<Option<AlertRecord>> {
        let root = get_watched_root(conn, root_id)?;
        let window_ns = root.burst_window_sec.max(1) * 1_000_000_000;
        let q = self.dehydrations.entry(root.id.clone()).or_default();
        q.push_back(ts_ns);
        while let Some(&front) = q.front() {
            if ts_ns - front > window_ns {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= DEFAULT_DEHYDRATION_BURST_COUNT {
            if is_root_snoozed(conn, &root.id, ts_ns)? {
                return Ok(None);
            }
            return Ok(Some(emit_coalesced_alert_with_autopin(
                conn,
                &root.id,
                "dehydration",
                "amber",
                q.len() as i64,
                ts_ns,
            )?));
        }
        Ok(None)
    }

    /// Evaluates silent-disconnect rules on a health probe sample.
    /// STRICTLY suppressed when `sample.network_online == false` (airplane mode / offline)
    /// or when inside the OS sleep/wake grace window.
    pub fn evaluate_disconnect(
        &mut self,
        conn: &Connection,
        sample: &ProbeSample,
        user_recently_editing: bool,
        in_sleep_grace: bool,
    ) -> Result<Option<AlertRecord>> {
        if !sample.network_online || in_sleep_grace {
            return Ok(None);
        }
        let root = get_watched_root(conn, &sample.root_id)?;
        let ts_ns = sample.sampled_at_sec.saturating_mul(1_000_000_000);
        if is_root_snoozed(conn, &root.id, ts_ns)? {
            return Ok(None);
        }

        let hb_stale = sample
            .heartbeat_age_sec
            .map(|age| age > root.disconnect_threshold_sec)
            .unwrap_or(false);
        let proc_gone = !sample.process_alive && root.heartbeat_glob.is_some();

        if user_recently_editing && (hb_stale || proc_gone) {
            return Ok(Some(emit_coalesced_alert_with_autopin(
                conn,
                &root.id,
                "silent_disconnect",
                "red",
                1,
                ts_ns,
            )?));
        }

        if sample.permission_denied {
            return Ok(Some(emit_coalesced_alert_with_autopin(
                conn,
                &root.id,
                "permission",
                "red",
                1,
                ts_ns,
            )?));
        }

        Ok(None)
    }
}

/// Inserts a new alert OR coalesces into an existing unacked alert of the same
/// kind/root inside the 30s cooldown window. Auto-pins the latest clean pre-incident
/// snapshot on first emission so quota GC cannot evict recovery evidence.
pub fn emit_coalesced_alert_with_autopin(
    conn: &Connection,
    root_id: &str,
    kind: &str,
    severity: &str,
    affected_count: i64,
    ts_ns: i64,
) -> Result<AlertRecord> {
    let existing: Option<(String, i64, Option<String>, i64)> = conn
        .query_row(
            "SELECT id, affected_count, pinned_snapshot_id, created_at
             FROM alerts
             WHERE root_id = ?1 AND kind = ?2 AND acked_at IS NULL AND created_at >= ?3
             ORDER BY created_at DESC LIMIT 1",
            params![root_id, kind, ts_ns - ALERT_COOLDOWN_NS],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;

    if let Some((id, prev_count, pinned_snap, created_at)) = existing {
        let new_count = prev_count.max(affected_count);
        conn.execute(
            "UPDATE alerts SET affected_count = ?1 WHERE id = ?2",
            params![new_count, id],
        )?;
        return Ok(AlertRecord {
            id,
            root_id: root_id.to_string(),
            kind: kind.to_string(),
            severity: severity.to_string(),
            affected_count: new_count,
            pinned_snapshot_id: pinned_snap,
            created_at,
            acked_at: None,
            snoozed_until: None,
        });
    }

    // Auto-pin the latest clean snapshot so GC cannot remove pre-incident evidence.
    let mut pinned_snapshot_id = None;
    if let Some(latest) = latest_snapshot(conn, root_id)? {
        if !latest.pinned {
            let _ = pin_snapshot(conn, &latest.id, true);
        }
        pinned_snapshot_id = Some(latest.id);
    }

    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let created_at = if ts_ns > 0 { ts_ns } else { now_ns() };
    conn.execute(
        "INSERT INTO alerts (id, root_id, kind, severity, affected_count, pinned_snapshot_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            root_id,
            kind,
            severity,
            affected_count,
            pinned_snapshot_id,
            created_at
        ],
    )?;

    Ok(AlertRecord {
        id,
        root_id: root_id.to_string(),
        kind: kind.to_string(),
        severity: severity.to_string(),
        affected_count,
        pinned_snapshot_id,
        created_at,
        acked_at: None,
        snoozed_until: None,
    })
}
