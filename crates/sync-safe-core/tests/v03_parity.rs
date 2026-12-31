use sync_safe_core::config::{SsvConfig, StorePaths};
use sync_safe_core::db::{open_store_db, set_meta, wal_passive_checkpoint};
use sync_safe_core::diagnostics::export_diagnostics_with_context;
use sync_safe_core::doctor::run_doctor;
use sync_safe_core::ipc_transport::{
    active_ipc_transport, read_frame_async, send_rpc_request, write_frame_async, IpcListener,
};
use sync_safe_core::ipc_types::{RpcRequest, RpcResponse};

#[test]
fn db_cache_size_and_wal_passive_checkpoint() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&paths).unwrap();

    let cache_size: i64 = conn
        .query_row("PRAGMA cache_size;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(cache_size, -4000, "SQLite cache_size must be capped at -4000 (~4 MiB)");

    set_meta(&conn, "soak_key", "soak_value").unwrap();
    let (busy, _log, _ckpt) = wal_passive_checkpoint(&conn).unwrap();
    assert_eq!(busy, 0);
}

#[test]
fn diagnostics_and_doctor_include_v03_redacted_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = StorePaths::from_root(tmp.path().join("store"));
    let conn = open_store_db(&paths).unwrap();
    let cfg = SsvConfig {
        install_channel: "homebrew".to_string(),
        ..Default::default()
    };

    let diag = export_diagnostics_with_context(&conn, &cfg, &paths, 123, false).unwrap();
    assert_eq!(diag.version, env!("CARGO_PKG_VERSION"));
    assert!(!diag.os_version.is_empty());
    assert_eq!(diag.ipc_transport, active_ipc_transport(&paths));
    assert_eq!(diag.install_channel, "homebrew");
    assert_eq!(diag.soak_uptime_sec, 123);
    assert!(!diag.paths_included);
    assert!(diag.watched_paths.is_empty());

    let doc = run_doctor(&conn, &paths.root, &[]).unwrap();
    assert_eq!(
        doc.ipc_transport.as_deref(),
        Some(active_ipc_transport(&paths))
    );
}

#[tokio::test]
async fn ipc_transport_roundtrip_owner_only() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = StorePaths::from_root(tmp.path().join("store"));
    let listener = IpcListener::bind(&paths).unwrap();
    let paths_client = paths.clone();

    let server_task = tokio::spawn(async move {
        let mut stream = listener.accept().await.unwrap();
        let payload = read_frame_async(&mut stream).await.unwrap().unwrap();
        let req: RpcRequest = serde_json::from_slice(&payload).unwrap();
        assert_eq!(req.method, "daemon.ping");
        let resp = RpcResponse::ok(req.id, serde_json::json!({ "ok": true, "v": "0.5.0" }));
        write_frame_async(&mut stream, &resp).await.unwrap();
        listener.cleanup();
    });

    let resp = tokio::task::spawn_blocking(move || {
        send_rpc_request(&paths_client, "daemon.ping", serde_json::json!({}))
    })
    .await
    .unwrap()
    .expect("expected daemon response")
    .unwrap();
    assert!(resp.error.is_none());
    assert_eq!(resp.result.unwrap()["v"], "0.5.0");
    server_task.await.unwrap();
}
