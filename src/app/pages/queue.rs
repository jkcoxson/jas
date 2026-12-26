use std::collections::HashSet;

use leptos::prelude::*;
use leptos_router::components::A;

use crate::app::{list_jobs, CancelJob, DeleteJob, QueueEntry};

fn format_ts(ts: Option<i64>) -> String {
    match ts {
        Some(ts) => chrono::DateTime::from_timestamp(ts, 0)
            .unwrap_or_default()
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        None => "-".to_string(),
    }
}

fn status_badge(status: &str) -> (&'static str, &str) {
    match status {
        "done" => ("job-badge job-done", "Success"),
        "failed" => ("job-badge job-failed", "Failure"),
        "running" => ("job-badge job-running", "Running"),
        "queued" => ("job-badge job-queued", "Queued"),
        "cancelled" => ("job-badge job-queued", "Cancelled"),
        _ => ("job-badge job-queued", status),
    }
}

#[component]
pub fn Queue() -> impl IntoView {
    let trigger = RwSignal::new(0u32);
    let expanded_details = RwSignal::new(HashSet::<String>::new());
    let cancel_action = ServerAction::<CancelJob>::new();
    let delete_action = ServerAction::<DeleteJob>::new();
    let jobs = Resource::new(move || trigger.get(), |_| list_jobs());

    Effect::new(move |_| {
        let cancel_version = cancel_action.version().get();
        let delete_version = delete_action.version().get();
        if cancel_version > 0 || delete_version > 0 {
            jobs.refetch();
        }
    });

    let has_active = move || {
        jobs.get()
            .and_then(|r| r.ok())
            .map(|js| js.iter().any(|j| j.status == "queued" || j.status == "running"))
            .unwrap_or(false)
    };

    // Re-poll every 3s while any job is queued or running.
    Effect::new(move |_| {
        if has_active() {
            #[cfg(target_arch = "wasm32")]
            {
                use wasm_bindgen::closure::Closure;
                use wasm_bindgen::JsCast;
                let cb: Closure<dyn FnMut()> = Closure::once(move || {
                    trigger.update(|n| *n += 1);
                });
                let _ = web_sys::window()
                    .expect("window")
                    .set_timeout_with_callback_and_timeout_and_arguments_0(
                        cb.as_ref().unchecked_ref(),
                        3_000,
                    );
                cb.forget();
            }
        }
    });

    view! {
        <div class="page">
            <div class="page-header">
                <h1>"Job Queue"</h1>
                <button
                    class="btn btn-sm btn-secondary"
                    on:click=move |_| trigger.update(|n| *n += 1)
                >
                    "Refresh"
                </button>
            </div>

            {move || cancel_action.value().get().and_then(Result::err).map(|e| view! {
                <p class="error">"Cancel failed: " {e.to_string()}</p>
            })}

            {move || delete_action.value().get().and_then(Result::err).map(|e| view! {
                <p class="error">"Delete failed: " {e.to_string()}</p>
            })}

            <Suspense fallback=|| view! { <p class="loading">"Loading jobs…"</p> }>
                {move || {
                    jobs.get()
                        .map(|result| match result {
                            Err(e) => {
                                view! {
                                    <p class="error">"Failed to load queue: " {e.to_string()}</p>
                                }
                                    .into_any()
                            }
                            Ok(entries) if entries.is_empty() => {
                                view! { <p class="muted">"No jobs yet."</p> }.into_any()
                            }
                            Ok(entries) => {
                                view! {
                                    <div class="queue-table-wrap">
                                        <table class="table">
                                            <thead>
                                                <tr>
                                                    <th>"App"</th>
                                                    <th>"Device"</th>
                                                    <th>"Kind"</th>
                                                    <th>"Status"</th>
                                                    <th>"Started"</th>
                                                    <th>"Finished"</th>
                                                    <th>"Actions"</th>
                                                </tr>
                                            </thead>
                                            <tbody>
                                                {entries
                                                    .into_iter()
                                                    .map(|j: QueueEntry| {
                                                        let device_href = format!(
                                                            "/devices/{}",
                                                            j.device_id,
                                                        );
                                                        let is_running = j.status == "running";
                                                        let is_active = is_running || j.status == "queued";
                                                        let is_finished = matches!(j.status.as_str(), "done" | "failed" | "cancelled");
                                                        let cancel_job_id = j.id.clone();
                                                        let (badge_class, status_label) = status_badge(&j.status);
                                                        let status_label = status_label.to_string();
                                                        let progress = j.progress;
                                                        let stage = j.stage.filter(|s| !s.trim().is_empty()).map(|s| {
                                                            s.strip_prefix("Verified; expires ")
                                                                .map(|expiry| format!("Profile verified. Expires {expiry}"))
                                                                .unwrap_or(s)
                                                        });
                                                        let error = j.error.filter(|e| !e.trim().is_empty());
                                                        let has_details = stage.is_some() || error.is_some();
                                                        let details_id = j.id.clone();
                                                        let toggle_id = j.id.clone();
                                                        view! {
                                                            <tr>
                                                                <td>{j.app_name}</td>
                                                                <td>
                                                                    <A
                                                                        href=device_href
                                                                        attr:class="nav-link"
                                                                    >
                                                                        {j.device_name}
                                                                    </A>
                                                                </td>
                                                                <td class="mono">{j.kind}</td>
                                                                <td>
                                                                    <span class=badge_class>
                                                                        {status_label}
                                                                    </span>
                                                                    {is_running
                                                                        .then(|| {
                                                                            view! {
                                                                                <div class="job-progress-bar-wrap">
                                                                                    <progress
                                                                                        max="100"
                                                                                        value=progress
                                                                                        class="job-progress-bar"
                                                                                    ></progress>
                                                                                    <span class="job-progress-pct">
                                                                                        {progress} "%"
                                                                                    </span>
                                                                                </div>
                                                                            }
                                                                        })}
                                                                    {has_details.then(|| view! {
                                                                        <details
                                                                            class="job-details"
                                                                            open=move || expanded_details.get().contains(&details_id)
                                                                        >
                                                                            <summary on:click=move |event| {
                                                                                event.prevent_default();
                                                                                expanded_details.update(|expanded| {
                                                                                    if !expanded.remove(&toggle_id) {
                                                                                        expanded.insert(toggle_id.clone());
                                                                                    }
                                                                                });
                                                                            }>"Details"</summary>
                                                                            <div class="job-details-content">
                                                                                {stage.map(|stage| view! {
                                                                                    <p>{stage}</p>
                                                                                })}
                                                                                {error.map(|error| view! {
                                                                                    <p class="error">{error}</p>
                                                                                })}
                                                                            </div>
                                                                        </details>
                                                                    })}
                                                                </td>
                                                                <td>{format_ts(j.started_at)}</td>
                                                                <td>{format_ts(j.finished_at)}</td>
                                                                <td>
                                                                    {is_active.then(|| view! {
                                                                        <button
                                                                            class="btn btn-sm btn-secondary"
                                                                            prop:disabled=move || cancel_action.pending().get()
                                                                            on:click=move |_| {
                                                                                cancel_action.dispatch(CancelJob { job_id: cancel_job_id.clone() });
                                                                            }
                                                                        >
                                                                            "Cancel"
                                                                        </button>
                                                                    })}
                                                                    {is_finished.then(|| view! {
                                                                        <button
                                                                            class="btn btn-sm btn-secondary"
                                                                            prop:disabled=move || delete_action.pending().get()
                                                                            on:click=move |_| {
                                                                                delete_action.dispatch(DeleteJob { job_id: j.id.clone() });
                                                                            }
                                                                        >
                                                                            "Delete"
                                                                        </button>
                                                                    })}
                                                                </td>
                                                            </tr>
                                                        }
                                                    })
                                                    .collect_view()}
                                            </tbody>
                                        </table>
                                    </div>
                                }
                                    .into_any()
                            }
                        })
                }}
            </Suspense>
        </div>
    }
}
