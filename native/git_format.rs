pub fn short_sha(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

pub fn short_ref(name: &str) -> &str {
    let name = name
        .strip_prefix("refs/heads/")
        .or_else(|| name.strip_prefix("refs/remotes/"))
        .unwrap_or(name);
    name.strip_prefix("origin/").unwrap_or(name)
}

pub fn checkout_label(branch: &str, sha: &str) -> String {
    if branch == "detached HEAD" || branch.is_empty() {
        format!("Detached {}", short_sha(sha))
    } else {
        branch.to_owned()
    }
}

pub fn format_relative_time_from(iso: &str, now_secs: i64) -> Option<String> {
    let ts = chrono::DateTime::parse_from_rfc3339(iso).ok()?.timestamp();
    let delta = (now_secs - ts).max(0);
    let text = if delta < 60 {
        "just now".to_string()
    } else if delta < 3600 {
        format!("{}m ago", delta / 60)
    } else if delta < 86_400 {
        format!("{}h ago", delta / 3600)
    } else if delta < 86_400 * 14 {
        format!("{}d ago", delta / 86_400)
    } else if delta < 86_400 * 60 {
        format!("{}w ago", delta / (86_400 * 7))
    } else if delta < 86_400 * 365 {
        format!("{}mo ago", delta / (86_400 * 30))
    } else {
        format!("{}y ago", delta / (86_400 * 365))
    };
    Some(text)
}

pub fn format_relative_time(iso: &str) -> Option<String> {
    format_relative_time_from(iso, chrono::Utc::now().timestamp())
}

#[cfg(test)]
mod tests {
    use super::format_relative_time_from;

    #[test]
    fn relative_time_parses_iso_timestamps_with_utc_and_offsets() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-06-15T12:00:00Z")
            .unwrap()
            .timestamp();
        assert_eq!(
            format_relative_time_from("2026-06-15T11:59:30Z", now).as_deref(),
            Some("just now")
        );
        assert_eq!(
            format_relative_time_from("2026-06-15T11:45:00Z", now).as_deref(),
            Some("15m ago")
        );
        assert_eq!(
            format_relative_time_from("2026-06-15T09:00:00Z", now).as_deref(),
            Some("3h ago")
        );
        assert_eq!(
            format_relative_time_from("2026-06-12T12:00:00Z", now).as_deref(),
            Some("3d ago")
        );
        assert_eq!(
            format_relative_time_from("2026-06-15T07:00:00-05:00", now).as_deref(),
            Some("just now")
        );
        assert_eq!(format_relative_time_from("not-a-date", now), None);
    }
}
