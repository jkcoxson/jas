// Shared UI components.

use leptos::prelude::*;

#[component]
pub fn LocalTimestamp(timestamp: Option<i64>) -> impl IntoView {
    let date = timestamp.and_then(|ts| chrono::DateTime::from_timestamp(ts, 0));
    let datetime = date.map(|date| date.to_rfc3339());
    let text = RwSignal::new(
        date.map(|date| date.format("%Y-%m-%d %H:%M:%S UTC").to_string())
            .unwrap_or_else(|| "-".to_string()),
    );

    #[cfg(feature = "hydrate")]
    Effect::new(move |_| {
        use wasm_bindgen::JsValue;

        if let Some(date) = date {
            let options = js_sys::Object::new();
            for (key, value) in [("dateStyle", "medium"), ("timeStyle", "long")] {
                let _ = js_sys::Reflect::set(
                    &options,
                    &JsValue::from_str(key),
                    &JsValue::from_str(value),
                );
            }
            let formatter = js_sys::Intl::DateTimeFormat::new(&js_sys::Array::new(), &options);
            let date = js_sys::Date::new(&JsValue::from_f64(date.timestamp() as f64 * 1000.0));
            if let Ok(value) = formatter.format().call1(&JsValue::UNDEFINED, &date) {
                if let Some(value) = value.as_string() {
                    text.set(value);
                }
            }
        }
    });

    view! { <time datetime=datetime>{move || text.get()}</time> }
}

#[component]
pub fn JobStage(stage: String) -> impl IntoView {
    let expiry = stage.strip_prefix("Verified; expires ").and_then(|expiry| {
        expiry
            .parse::<chrono::DateTime<chrono::Utc>>()
            .ok()
            .or_else(|| {
                chrono::NaiveDateTime::parse_from_str(expiry, "%Y-%m-%d %H:%M:%S%.f UTC")
                    .ok()
                    .map(|date| date.and_utc())
            })
    });
    match expiry {
        Some(expiry) => view! {
            "Profile verified. Expires "
            <LocalTimestamp timestamp=Some(expiry.timestamp()) />
        }
        .into_any(),
        None => stage.into_any(),
    }
}

/// Formats a remaining duration (in seconds) as a single rounded-up unit:
/// days while >= 1 day, then hours while >= 1 hour, then minutes while >= 1
/// minute, then seconds. Always rounds up (e.g. 6.1 days -> "7d", 5.9 days ->
/// "6d") so the counter never understates how much time is left.
pub fn round_up_duration(remaining_secs: i64) -> String {
    if remaining_secs <= 0 {
        return "Expired".to_string();
    }
    if remaining_secs >= 86400 {
        let days = (remaining_secs as f64 / 86400.0).ceil() as i64;
        format!("{days}d")
    } else if remaining_secs >= 3600 {
        let hours = (remaining_secs as f64 / 3600.0).ceil() as i64;
        format!("{hours}h")
    } else if remaining_secs >= 60 {
        let mins = (remaining_secs as f64 / 60.0).ceil() as i64;
        format!("{mins}m")
    } else {
        format!("{remaining_secs}s")
    }
}

/// Prompt for destrictive actions, calls the browser's alert and
/// returns what the user chooses.
pub fn confirm(message: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.confirm_with_message(message).ok())
            .unwrap_or(false)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = message;
        false
    }
}
