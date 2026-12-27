use axum::{
    extract::{Path, Query, Request, State},
    http::StatusCode,
    Json,
};
use futures_util::StreamExt;
use leptos::prelude::ServerFnError;
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;

use super::{
    db, sideload,
    state::{AppState, JobKind, JobRequest},
};

#[derive(serde::Deserialize)]
pub struct InstallOptions {
    account_id: String,
    store: bool,
}

pub async fn install(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Query(options): Query<InstallOptions>,
    request: Request,
) -> Result<Json<String>, (StatusCode, String)> {
    validate_install(&state, &device_id, &options.account_id)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let file = new_upload(&state)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut writer = tokio::fs::File::from_std(
        file.reopen()
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
    );
    let mut stream = request.into_body().into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|e| (StatusCode::BAD_REQUEST, format!("Upload interrupted: {e}")))?;
        writer
            .write_all(&chunk)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    writer
        .flush()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    drop(writer);
    queue_install(&state, device_id, options.account_id, file, options.store)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

pub async fn validate_install(
    state: &AppState,
    device_id: &str,
    account_id: &str,
) -> Result<(), ServerFnError> {
    if device_id.is_empty() {
        return Err(ServerFnError::new(
            "device_id is empty, form submission bug",
        ));
    }
    if account_id.is_empty() {
        return Err(ServerFnError::new("account_id is empty, select an account"));
    }

    // Verify the device exists and is reachable before doing any work. A quick
    // TCP probe here means a disconnected device fails fast with a clear error
    // instead of ~10s into a sign+install.
    let device = db::get_device(&state.db, &device_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .ok_or_else(|| ServerFnError::new(format!("Device '{device_id}' not found in DB")))?;

    sideload::tcp_ping(&device.ip, device.mdns_ip.as_deref(), device.port)
        .await
        .map_err(|e| {
            ServerFnError::new(format!(
                "Device is not reachable ({e}). Make sure it is powered on and on the same network, then try again."
            ))
        })?;

    let account_exists = sqlx::query_scalar!(
        "SELECT COUNT(*) FROM apple_accounts WHERE id = ?",
        account_id
    )
    .fetch_one(&state.db)
    .await
    .map_err(|e| ServerFnError::new(e.to_string()))?;
    if account_exists == 0 {
        return Err(ServerFnError::new(format!(
            "Account '{account_id}' not found in DB"
        )));
    }

    Ok(())
}

pub async fn new_upload(state: &AppState) -> Result<NamedTempFile, ServerFnError> {
    let dir = std::path::Path::new(&state.config.storage.ipa_dir).join(".uploads");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    tempfile::Builder::new()
        .prefix("jas_")
        .suffix(".ipa")
        .tempfile_in(dir)
        .map_err(|e| ServerFnError::new(e.to_string()))
}

pub async fn queue_install(
    state: &AppState,
    device_id: String,
    account_id: String,
    file: NamedTempFile,
    store: bool,
) -> Result<String, ServerFnError> {
    let path = file.path().to_path_buf();
    let info = tokio::task::spawn_blocking(move || sideload::read_ipa_info_from_path(&path))
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .map_err(|e| ServerFnError::new(format!("Could not read IPA metadata: {e}")))?;
    let path = if store {
        std::path::Path::new(&state.config.storage.ipa_dir)
            .join(format!("jas_{}.ipa", uuid::Uuid::new_v4()))
    } else {
        file.path().to_path_buf()
    };
    let ipa_path = path.to_string_lossy().into_owned();
    let permit = state
        .job_tx
        .reserve()
        .await
        .map_err(|_| ServerFnError::new("Job queue unavailable"))?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let proposed_app_id = uuid::Uuid::new_v4().to_string();
    let app_id = db::upsert_app(
        &mut *tx,
        &proposed_app_id,
        &device_id,
        &info.bundle_id,
        &info.display_name,
        info.version.as_deref(),
        store.then_some(ipa_path.as_str()),
        Some(&account_id),
    )
    .await
    .map_err(|e| ServerFnError::new(format!("upsert_app failed: {e}")))?;

    let job_id = uuid::Uuid::new_v4().to_string();
    db::insert_job(&mut *tx, &job_id, &app_id, "install")
        .await
        .map_err(|e| ServerFnError::new(format!("insert_job failed (app_id={app_id}): {e}")))?;

    let temporary_file = if store {
        file.persist(&path)
            .map_err(|e| ServerFnError::new(e.to_string()))?;
        None
    } else {
        Some(file.into_temp_path())
    };
    let req = JobRequest {
        job_id: job_id.clone(),
        app_id,
        device_id: device_id.clone(),
        account_id,
        kind: JobKind::Install {
            ipa_path,
            temporary_file,
        },
    };

    if let Err(error) = tx.commit().await {
        let _ = tokio::fs::remove_file(path).await;
        return Err(ServerFnError::new(error.to_string()));
    }
    permit.send(req);
    Ok(job_id)
}

pub async fn initialize(state: &AppState) -> anyhow::Result<std::fs::File> {
    use std::{collections::HashSet, fs::OpenOptions, path::Path};

    let directory = Path::new(&state.config.storage.ipa_dir);
    let staging = directory.join(".uploads");
    tokio::fs::create_dir_all(&staging).await?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(staging.join(".lock"))?;
    lock.try_lock().map_err(|error| {
        anyhow::anyhow!(
            "Could not lock IPA upload storage. Check for another JAS instance: {error}"
        )
    })?;

    let paths: Vec<String> =
        sqlx::query_scalar("SELECT ipa_path FROM apps WHERE ipa_path IS NOT NULL")
            .fetch_all(&state.db)
            .await?;
    let mut referenced = HashSet::new();
    for path in paths {
        match tokio::fs::canonicalize(&path).await {
            Ok(path) => {
                referenced.insert(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }

    sqlx::query(
        "UPDATE jobs SET status = 'failed', error = 'Server restarted before the job completed. Try again.',
         finished_at = ? WHERE status IN ('queued', 'running')",
    )
    .bind(chrono::Utc::now().timestamp())
    .execute(&state.db)
    .await?;

    for directory in [staging.as_path(), directory] {
        if let Err(error) = remove_unused_uploads(directory, &referenced).await {
            tracing::warn!(
                "IPA upload cleanup failed for {}: {error}",
                directory.display()
            );
        }
    }
    Ok(lock)
}

async fn remove_unused_uploads(
    directory: &std::path::Path,
    referenced: &std::collections::HashSet<std::path::PathBuf>,
) -> std::io::Result<()> {
    let mut entries = tokio::fs::read_dir(directory).await?;
    while let Some(entry) = entries.next_entry().await? {
        if !entry.file_type().await?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(identifier) = name
            .to_str()
            .and_then(|name| name.strip_prefix("jas_"))
            .and_then(|name| name.strip_suffix(".ipa"))
        else {
            continue;
        };
        let generated = uuid::Uuid::parse_str(identifier).is_ok()
            || (identifier.len() == 6
                && identifier.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        if !generated {
            continue;
        }
        let path = entry.path();
        if referenced.contains(&tokio::fs::canonicalize(&path).await?) {
            continue;
        }
        match tokio::fs::remove_file(&path).await {
            Ok(()) => tracing::info!("Removed unused IPA upload {}", path.display()),
            Err(error) => tracing::warn!("Could not remove IPA upload {}: {error}", path.display()),
        }
    }
    Ok(())
}
