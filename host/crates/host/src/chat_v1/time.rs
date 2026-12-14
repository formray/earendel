//! Open WebUI's «time» built-in tools in the new chat (1.37.0): today's chat offers
//! `get_current_timestamp` and `calculate_timestamp` on every turn (tools/builtin.py 161-245; a
//! cloud model keeps them, `cloud_gate::CLOUD_BUILTINS`), and its date line ends saying to call the
//! first for the exact time (`context_budget.py today_line`). Arc has no tool of its own for the time,
//! so the host keeps these (coordinator, 2026-12-04), with today's specs and answers: Python's
//! `json.dumps` of the same keys, times in `isoformat`, the person's zone as the user's.

use serde_json::{json, Value};

pub const NOW: &str = "get_current_timestamp";
pub const CALCULATE: &str = "calculate_timestamp";

/// The two tools as b17 offers them (docs/0.5.0/evidence/composer-2026-12-04/oracle-b17).
pub fn tools() -> Vec<Value> {
    let int = |what: &str| json!({"default": 0, "description": format!("Number of {what} to subtract from current time (default: 0)"), "type": "integer"});
    vec![
        json!({"type": "function", "function": {"name": NOW, "description": "Get the current Unix timestamp in seconds.",
            "parameters": {"type": "object", "properties": {}}}}),
        json!({"type": "function", "function": {"name": CALCULATE,
            "description": "Get the current Unix timestamp, optionally adjusted by days, weeks, months, or years.\nUse this to calculate timestamps for date filtering in search functions.\nExamples: \"last week\" = weeks_ago=1, \"3 days ago\" = days_ago=3, \"a year ago\" = years_ago=1",
            "parameters": {"type": "object", "properties": {"days_ago": int("days"), "weeks_ago": int("weeks"), "months_ago": int("months"), "years_ago": int("years")}}}}),
    ]
}

pub fn is_tool(name: &str) -> bool {
    name == NOW || name == CALCULATE
}

/// A call of one of them at `now_us` (microseconds since the epoch, UTC), the person's `zone` and
/// its offset then (`offset_at(seconds) -> seconds east`): the answer and whether it is not an error.
pub fn call(name: &str, args: &Value, now_us: i64, zone: Option<&str>, offset_at: &dyn Fn(i64) -> i64) -> (bool, String) {
    let mut out: Vec<(&str, String)> = vec![("current_timestamp", now_us.div_euclid(1_000_000).to_string()), ("current_iso", quoted(&iso(now_us, 0)))];
    let mut then = None;
    if name == CALCULATE {
        let mut n = [0i64; 4];
        for (i, key) in ["days_ago", "weeks_ago", "months_ago", "years_ago"].iter().enumerate() {
            match args.get(*key) {
                None | Some(Value::Null) => {}
                Some(v) => match v.as_i64() {
                    Some(x) => n[i] = x,
                    // Today Python fails on such a value with a message that depends on which one
                    // it is; the answer is an error here too, in plain words.
                    None => return (false, format!("{{\"error\": {}}}", quoted_ascii(&format!("{key} must be a whole number")))),
                },
            }
        }
        let [days, weeks, months, years] = n;
        let mut at = now_us - (days + weeks * 7) * 86_400_000_000;
        if months > 0 || years > 0 {
            at = minus_months(at, months + years * 12);
        }
        out.push(("calculated_timestamp", at.div_euclid(1_000_000).to_string()));
        out.push(("calculated_iso", quoted(&iso(at, 0))));
        then = Some(at);
    }
    if let Some(zone) = zone.filter(|z| !z.is_empty()) {
        out.push(("user_local_iso", quoted(&iso(now_us, offset_at(now_us.div_euclid(1_000_000))))));
        if let Some(at) = then {
            out.push(("calculated_local_iso", quoted(&iso(at, offset_at(at.div_euclid(1_000_000))))));
        }
        out.push(("user_timezone", quoted(zone)));
    }
    let body: Vec<String> = out.iter().map(|(k, v)| format!("\"{k}\": {v}")).collect();
    (true, format!("{{{}}}", body.join(", ")))
}

/// A JSON string as `json.dumps(..., ensure_ascii=False)` writes it (the texts here are ASCII).
fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

fn quoted_ascii(s: &str) -> String {
    s.chars().fold(String::from("\""), |mut out, c| {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (' '..='~').contains(&c) => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
        }
        out
    }) + "\""
}

/// Python's `datetime.isoformat()` of the instant `us` at `offset` seconds east: microseconds only
/// when not zero, the offset as `+HH:MM`.
fn iso(us: i64, offset: i64) -> String {
    let local = us + offset * 1_000_000;
    let (secs, micros) = (local.div_euclid(1_000_000), local.rem_euclid(1_000_000));
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    let mut out = format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60);
    if micros != 0 {
        out.push_str(&format!(".{micros:06}"));
    }
    let sign = if offset < 0 { '-' } else { '+' };
    let o = offset.abs();
    out.push_str(&format!("{sign}{:02}:{:02}", o / 3600, o % 3600 / 60));
    out
}

/// `dateutil.relativedelta(months=n)` subtracted from the instant `us` (UTC): the same day of the
/// month `n` months earlier, the month's last day when it has fewer.
fn minus_months(us: i64, n: i64) -> i64 {
    let day_us = 86_400_000_000;
    let (days, within) = (us.div_euclid(day_us), us.rem_euclid(day_us));
    let (y, m, d) = civil(days);
    let index = y * 12 + (m as i64 - 1) - n;
    let (ny, nm) = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
    let last = days_in_month(ny, nm);
    days_from_civil(ny, nm, d.min(last)) * day_us + within
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Year, month, day of a day count since 1970-01-01 (H. Hinnant).
fn civil(days: i64) -> (i64, u32, u32) {
    let (y, m, d, _, _, _) = earendel_job::developer_tools::civil(days * 86_400);
    (y, m, d)
}

/// Days since 1970-01-01 of a date (H. Hinnant).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-04 18:40:12.345678 UTC; Rome is one hour east then.
    const NOW_US: i64 = 1_796_409_612_345_678;

    fn rome(_: i64) -> i64 {
        3600
    }

    #[test]
    fn the_answers_are_todays_json() {
        assert_eq!(
            call(NOW, &json!({}), NOW_US, Some("Europe/Rome"), &rome),
            (true, "{\"current_timestamp\": 1796409612, \"current_iso\": \"2026-12-04T18:40:12.345678+00:00\", \"user_local_iso\": \"2026-12-04T19:40:12.345678+01:00\", \"user_timezone\": \"Europe/Rome\"}".into())
        );
        // No zone: no local time; a whole second has no fraction, as isoformat writes it.
        assert_eq!(call(NOW, &json!({}), 1_796_409_612_000_000, None, &rome).1, "{\"current_timestamp\": 1796409612, \"current_iso\": \"2026-12-04T18:40:12+00:00\"}");
        let (_, week) = call(CALCULATE, &json!({"weeks_ago": 1, "days_ago": 2}), NOW_US, None, &rome);
        assert_eq!(week, "{\"current_timestamp\": 1796409612, \"current_iso\": \"2026-12-04T18:40:12.345678+00:00\", \"calculated_timestamp\": 1795632012, \"calculated_iso\": \"2026-11-25T18:40:12.345678+00:00\"}");
        let (_, local) = call(CALCULATE, &json!({"days_ago": 1}), NOW_US, Some("Europe/Rome"), &rome);
        assert!(local.ends_with("\"calculated_iso\": \"2026-12-03T18:40:12.345678+00:00\", \"user_local_iso\": \"2026-12-04T19:40:12.345678+01:00\", \"calculated_local_iso\": \"2026-12-03T19:40:12.345678+01:00\", \"user_timezone\": \"Europe/Rome\"}"), "{local}");
        assert_eq!(call(CALCULATE, &json!({"days_ago": "3"}), NOW_US, None, &rome), (false, "{\"error\": \"days_ago must be a whole number\"}".into()));
    }

    #[test]
    fn months_and_years_go_back_on_the_calendar_as_relativedelta() {
        let at = |y: i64, m: u32, d: u32| days_from_civil(y, m, d) * 86_400_000_000 + 3_600_000_000;
        assert_eq!(minus_months(at(2026, 3, 31), 1), at(2026, 2, 28));
        assert_eq!(minus_months(at(2024, 3, 31), 1), at(2024, 2, 29));
        assert_eq!(minus_months(at(2026, 12, 4), 12), at(2025, 12, 4));
        assert_eq!(minus_months(at(2026, 1, 15), 2), at(2025, 11, 15));
        assert_eq!(iso(at(2026, 1, 15), 0), "2026-01-15T01:00:00+00:00");
    }

    #[test]
    fn the_specs_are_todays() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/engine-1.jsonl");
        let body: Value = serde_json::from_str::<Value>(std::fs::read_to_string(path).unwrap().lines().next().unwrap()).unwrap()["body"].clone();
        let recorded: Vec<Value> = body["tools"].as_array().unwrap().iter().filter(|t| is_tool(t["function"]["name"].as_str().unwrap())).cloned().collect();
        assert_eq!(recorded, tools());
    }
}
