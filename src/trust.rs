//! OKF v0.3 lifecycle and review events. These are declarations, never credentials.
use super::*;
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Value, json};

pub(crate) fn instant(raw: &str) -> Option<DateTime<Utc>> {
    if raw.len() == 10 {
        let date = NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()?;
        return (date.to_string() == raw).then_some(date.and_hms_opt(0, 0, 0)?.and_utc());
    }
    if !matches!(raw.as_bytes().get(10), Some(b'T' | b't')) {
        return None;
    }
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}
pub(crate) fn actor(s: &str) -> bool {
    !s.contains(char::is_control)
        && s.trim() == s
        && s.split_once([':', '/']).is_some_and(|(who, id)| {
            !who.is_empty() && !who.contains(char::is_whitespace) && !id.trim().is_empty()
        })
}
pub(crate) fn absent(v: &Value) -> bool {
    v.is_null()
        || v.as_str().is_some_and(|s| s.trim().is_empty())
        || v.as_array().is_some_and(Vec::is_empty)
}

pub(crate) fn list<'a>(v: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>> {
    ensure!(v.is_object(), "expected OKF mapping");
    let value = &mut v[key];
    if !value.is_array() {
        let one = value.take();
        *value = Value::Array(if absent(&one) { vec![] } else { vec![one] });
    }
    value.as_array_mut().context("expected list")
}
fn event(v: &Value) -> Option<(&str, &str, DateTime<Utc>)> {
    let by = v["by"].as_str().filter(|s| actor(s))?;
    let at = v["at"].as_str()?;
    Some((by, at, instant(at)?))
}

// Avoid promoting an inherited verification, even on a same-day edit.
// Date-only source fields are midnight UTC, never local midnight.
pub(crate) fn generation(meta: &Value, now: DateTime<Utc>) -> Result<String> {
    for old in knowledge::items(&meta["verified"]) {
        if let Some((_, _, at)) = event(old) {
            ensure!(
                at < now,
                "review at or after the new revision, check timestamps before updating"
            );
        }
    }
    if let Some(at) = meta["generated"]["at"].as_str().and_then(instant) {
        ensure!(at <= now, "future revision");
    }
    Ok(now.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true))
}

pub(crate) fn add(meta: &mut Value, local: &Path, reviewer: &str, at: &str) -> Result<()> {
    ensure!(
        actor(reviewer),
        "provide reviewer as human:id, team:id or producer/version"
    );
    ensure!(
        absent(&meta["x-okctx-inputs"]) || meta["x-okctx-inputs"].is_object(),
        "invalid tracked inputs"
    );
    ensure!(
        lifecycle::checks(meta, local)
            .iter()
            .all(|r| r[1] == "unchanged"),
        "review changed inputs and explicitly refresh --track before verification"
    );
    if !absent(&meta["generated"]) {
        let (_, _, generated) =
            event(&meta["generated"]).context("invalid generated actor or timestamp")?;
        ensure!(
            instant(at).context("invalid timestamp")? >= generated,
            "future revision"
        );
    }
    list(meta, "verified")?.push(json!({"by":reviewer,"at":at}));
    Ok(())
}

pub(crate) struct Trust<'a> {
    pub tier: &'static str,
    pub current: usize,
    pub prior: usize,
    pub invalid: usize,
    pub status: &'a str,
    pub expiry: &'static str,
    pub replacement: Option<String>,
    pub reason: Option<&'static str>,
    pub reviews: Vec<Value>,
}

pub(crate) fn evaluate<'a>(id: &str, m: &'a Value, now: DateTime<Utc>) -> Trust<'a> {
    let generated = event(&m["generated"]).map(|x| x.2);
    let invalid_generation = !absent(&m["generated"]) && generated.is_none();
    let mut future = generated.is_some_and(|at| at > now);
    let mut current = 0;
    let mut prior = 0;
    let mut invalid = 0;
    let mut human = false;
    let mut entries = Vec::new();
    for v in knowledge::items(&m["verified"]) {
        let Some((by, raw, at)) = event(v) else {
            invalid += 1;
            continue;
        };
        future |= at > now;
        let state = if invalid_generation {
            invalid += 1;
            "unknown"
        } else if generated.is_some_and(|date| at < date) {
            prior += 1;
            "prior"
        } else {
            current += 1;
            human |= by.starts_with("human:");
            "current"
        };
        entries.push((at, json!(["review", by, raw, state])));
    }
    entries.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    let tier = if human {
        "human-reviewed"
    } else if current > 0 {
        "machine-confirmed"
    } else {
        "unverified"
    };
    let status = if absent(&m["status"]) {
        "stable"
    } else {
        m["status"].as_str().unwrap_or("invalid")
    };
    let expiry = if absent(&m["stale_after"]) {
        "none"
    } else {
        match m["stale_after"].as_str().and_then(instant) {
            Some(at) if now >= at => "due",
            Some(_) => "pending",
            None => "invalid",
        }
    };
    let replacement = if status == "deprecated" {
        m["superseded_by"]
            .as_str()
            .and_then(|s| knowledge::target(id, s))
    } else {
        None
    };
    let reason = match () {
        _ if invalid_generation => Some("invalid_generation"),
        _ if future => Some("future_event"),
        _ if expiry == "invalid" => Some("invalid_stale_after"),
        _ if expiry == "due" => Some("stale_after"),
        _ if status == "draft" => Some("draft"),
        _ if status == "deprecated" => Some("deprecated"),
        _ if status != "stable" => Some("unknown_status"),
        _ if invalid > 0 => Some("invalid_review"),
        _ if current == 0 && prior > 0 => Some("prior_review"),
        _ => None,
    };
    Trust {
        tier,
        current,
        prior,
        invalid,
        status,
        expiry,
        replacement,
        reason,
        reviews: entries.into_iter().map(|(_, row)| row).collect(),
    }
}

#[derive(clap::Args)]
pub struct Verify {
    /// Existing project concept, e.g. project:release.md
    id: String,
    /// Actual reviewer. Use human:id only after a person has verified this revision.
    #[arg(long)]
    by: String,
    /// Append the event without changing the Markdown body or concept version
    #[arg(long, requires = "expect")]
    apply: bool,
    /// File revision from the preview or a fresh --inspect
    #[arg(long, requires = "apply", value_name = "REVISION")]
    expect: Option<String>,
}
pub(crate) fn verify(v: Verify, local: &Path, global: &Path, cache: &Path) -> Result<()> {
    ensure!(v.id.starts_with("project:"), "verification is project-only");
    let path = document(local, global, &v.id)?;
    let raw = fs::read_to_string(&path)?;
    let (_, body) = parse(&raw, &v.id)?.context("not an OKF concept")?;
    let mut revision = lifecycle::digest(raw.as_bytes());
    if let Some(expected) = &v.expect {
        ensure!(expected == &revision, "revision changed, review again");
    }
    let mut meta = knowledge::front(&raw)?;
    let now = Utc::now();
    let before = evaluate(&v.id, &meta, now).tier;
    let at = now.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);
    add(&mut meta, local, &v.by, &at)?;
    let after = evaluate(&v.id, &meta, now).tier;
    if v.apply {
        let draft = knowledge::assemble(meta, &raw, body)?;
        let (_, saved) = parse(&draft, &v.id)?.context("invalid revision")?;
        ensure!(saved == body, "review would alter the Markdown body");
        lifecycle::publish(local, &path, &draft, v.expect.as_deref(), cache)?;
        revision = lifecycle::digest(draft.as_bytes());
    }
    println!(
        "{}",
        json!({"kind":"verify","id":v.id,"by":v.by,"before":before,"after":after,"applied":v.apply,"revision":revision})
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn date_only_uses_utc_and_review_deadlines_are_inclusive() {
        let t = instant("2026-04-01").unwrap();
        assert_eq!(Some(t), instant("2026-04-01T09:00:00+09:00"));
        for bad in [
            "01/02/2026",
            "2026-02-29",
            "2026-04-01T09:00:00",
            "2026-4-1",
            "2026-04-01 12:10:11Z",
        ] {
            assert_eq!(instant(bad), None);
        }
        let v = json!({"stale_after":"2026-04-01T09:00:00+09:00","verified":{"by":"human:a","at":"2026-03-30"}});
        assert_eq!(evaluate("project:x.md", &v, t).expiry, "due");
        assert_eq!(evaluate("project:x.md", &v, t).tier, "human-reviewed");
        assert_eq!(
            evaluate("project:x.md", &v, t - chrono::TimeDelta::seconds(1)).expiry,
            "pending"
        );
    }
}
