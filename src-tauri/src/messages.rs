//! The same translation catalog the UI uses, for text the Rust side writes itself
//! (notifications and the tray menu). Plural entries pick "one" or "other".

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

const EN: &str = include_str!("../../ui/src/locales/en.json");

fn catalog() -> &'static HashMap<String, Value> {
    static CATALOG: OnceLock<HashMap<String, Value>> = OnceLock::new();
    CATALOG.get_or_init(|| serde_json::from_str(EN).expect("en.json is valid JSON"))
}

/// Looks up `key` and fills `{name}` placeholders. Unknown keys return the key itself.
pub fn t(key: &str, vars: &[(&str, &str)]) -> String {
    let count = vars
        .iter()
        .find(|(k, _)| *k == "count")
        .and_then(|(_, v)| v.parse::<i64>().ok());
    let text = match catalog().get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(forms)) => {
            let form = if count == Some(1) { "one" } else { "other" };
            forms
                .get(form)
                .or_else(|| forms.get("other"))
                .and_then(|v| v.as_str())
                .unwrap_or(key)
                .to_string()
        }
        _ => key.to_string(),
    };
    vars.iter()
        .fold(text, |acc, (k, v)| acc.replace(&format!("{{{k}}}"), v))
}

pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plurals_and_placeholders() {
        assert_eq!(
            t("notify.title_today", &[("count", "1")]),
            "Today: 1 occasion"
        );
        assert_eq!(
            t("notify.title_today", &[("count", "3")]),
            "Today: 3 occasions"
        );
        assert_eq!(
            t("notify.line", &[("who", "Anna"), ("what", "birthday")]),
            "Anna: birthday"
        );
        assert_eq!(t("no.such.key", &[]), "no.such.key");
        assert_eq!(capitalize("éclair"), "Éclair");
    }
}
