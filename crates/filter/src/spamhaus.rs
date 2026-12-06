//! Spamhaus DQS over its HTTPS API, cached in `CACHE`.
//!
//! `200` with `{"resp":[codes]}` means listed, `404` means clean. Any other answer or a
//! network error counts as clean and is not cached: a Spamhaus outage must not stop mail.

use worker::{Date, Env, Fetch, Headers, Request, RequestInit};

/// Return codes for `zone/query` (e.g. `ZEN/192.0.2.1`, `DBL/example.com`), empty if
/// clean, and a one-line note for the verdict log.
pub async fn lookup(env: &Env, zone_query: &str, cache_secs: u64) -> (Vec<u16>, String) {
    let cache_key = format!("sh:v1:{zone_query}");
    let kv = env.kv("CACHE").ok();
    if let Some(kv) = &kv
        && let Ok(Some(codes)) = kv.get(&cache_key).json::<Vec<u16>>().await
    {
        return (codes, "cached".into());
    }
    let Ok(key) = env.secret("SPAMHAUS_DQS_KEY").map(|k| k.to_string()) else {
        return (Vec::new(), "no key".into());
    };
    let start = Date::now().as_millis();
    let fetched: worker::Result<(u16, String)> = async {
        let headers = Headers::new();
        headers.set("Authorization", &format!("Bearer {key}"))?;
        let mut init = RequestInit::new();
        init.with_headers(headers);
        let url = format!("https://apibl.spamhaus.net/lookup/v1/{zone_query}");
        let mut resp = Fetch::Request(Request::new_with_init(&url, &init)?)
            .send()
            .await?;
        let status = resp.status_code();
        let body = resp.text().await.unwrap_or_default();
        Ok((status, body))
    }
    .await;
    let ms = Date::now().as_millis() - start;
    let codes = match &fetched {
        Ok((200, body)) => serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v.get("resp").cloned())
            .and_then(|r| serde_json::from_value::<Vec<u16>>(r).ok()),
        Ok((404, _)) => Some(Vec::new()),
        _ => None,
    };
    let note = match &fetched {
        Ok((status, _)) => format!("{status} ({ms} ms)"),
        Err(e) => format!("err {e} ({ms} ms)"),
    };
    match codes {
        Some(codes) => {
            if let Some(kv) = &kv
                && let Ok(put) = kv.put(&cache_key, &codes)
                && let Err(e) = put.expiration_ttl(cache_secs.max(60)).execute().await
            {
                worker::console_error!("spamhaus cache write failed: {e}");
            }
            (codes, note)
        }
        None => (Vec::new(), note),
    }
}
