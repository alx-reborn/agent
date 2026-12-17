//! What an account's auth.json holds, as short lines. Never prints a secret.

use serde_json::{Map, Value};

pub fn entries(text: &str) -> Map<String, Value> {
    match serde_json::from_str(text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

fn kind(entry: &Value) -> &str {
    entry.get("type").and_then(Value::as_str).unwrap_or("?")
}

/// `anthropic (oauth), minimax (api_key)`
pub fn summary(text: &str) -> String {
    let all = entries(text);
    let parts: Vec<String> = all
        .iter()
        .map(|(id, e)| format!("{id} ({})", kind(e)))
        .collect();
    parts.join(", ")
}

/// What a login changed, one line per provider; empty when nothing did.
pub fn changes(before: &str, after: &str) -> Vec<String> {
    let (before, after) = (entries(before), entries(after));
    let mut lines = vec![];
    for (id, new) in &after {
        match before.get(id) {
            Some(old) if old == new => {}
            Some(old) if kind(old) != kind(new) => lines.push(format!(
                "{id}: the {} entry was replaced by an {} entry",
                kind(old),
                kind(new)
            )),
            Some(_) => lines.push(format!("{id}: the {} entry was updated", kind(new))),
            None => lines.push(format!("{id}: a new {} entry", kind(new))),
        }
    }
    lines
}

/// One word for a provider: `ok`, `expired` (an OAuth access token past its time; the agent
/// renews it with the refresh token when it runs) or `missing`. `check` is the JSON the
/// agent's `auth check --json` printed, `entry` the provider's entry in auth.json.
pub fn verdict(check: &str, entry: &Value, now_ms: i64) -> &'static str {
    let ready = serde_json::from_str::<Value>(check)
        .ok()
        .is_some_and(|v| v.get("status").and_then(Value::as_str) == Some("ready"));
    let expires = entry.get("expires").and_then(Value::as_i64);
    match (ready, kind(entry), expires) {
        (false, ..) => "missing",
        (true, "oauth", Some(at)) if at <= now_ms => "expired",
        _ => "ok",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = r#"{"minimax":{"type":"api_key","key":"SECRET"}}"#;
    const BOTH: &str = r#"{"minimax":{"type":"api_key","key":"SECRET"},
        "anthropic":{"type":"oauth","refresh":"r","access":"a","expires":5}}"#;

    #[test]
    fn the_summary_has_kinds_and_no_secrets() {
        assert_eq!(summary(BOTH), "anthropic (oauth), minimax (api_key)");
        assert_eq!(summary("junk"), "");
    }

    #[test]
    fn changes_tell_new_replaced_updated_and_nothing() {
        assert!(changes(KEY, KEY).is_empty());
        assert_eq!(changes(KEY, BOTH), ["anthropic: a new oauth entry"]);
        let replaced = r#"{"minimax":{"type":"oauth","refresh":"r","access":"a","expires":5}}"#;
        assert_eq!(
            changes(KEY, replaced),
            ["minimax: the api_key entry was replaced by an oauth entry"]
        );
        let newer = BOTH.replace("\"a\"", "\"b\"");
        assert_eq!(
            changes(BOTH, &newer),
            ["anthropic: the oauth entry was updated"]
        );
    }

    #[test]
    fn verdicts() {
        let ready = r#"{"status":"ready"}"#;
        let off = r#"{"status":"not_ready"}"#;
        let oauth =
            |at: i64| serde_json::json!({"type":"oauth","refresh":"r","access":"a","expires":at});
        assert_eq!(verdict(ready, &oauth(10), 5), "ok");
        assert_eq!(verdict(ready, &oauth(5), 5), "expired");
        assert_eq!(verdict(off, &oauth(10), 5), "missing");
        assert_eq!(verdict("junk", &oauth(10), 5), "missing");
        assert_eq!(
            verdict(ready, &serde_json::json!({"type":"api_key"}), 5),
            "ok"
        );
    }
}
