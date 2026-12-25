//! Cron parsing and next-run arithmetic for scheduled automations.
//!
//! ZCode delegates these calculations to `croner` and a small custom schedule
//! engine. This module keeps the same externally visible rules without adding a
//! JavaScript runtime:
//!
//! - standard five-field cron with lists, ranges, steps and month/weekday
//!   names, evaluated in the local timezone;
//! - `delayMinutes` becomes a one-shot schedule anchored at the host clock;
//! - custom "every N units" rules are authoritative `ScheduleRule` values, so
//!   long intervals are not distorted by cron field ceilings.

use anyhow::{Result, bail};
use chrono::{Datelike, Days, Local, NaiveDate, TimeZone, Timelike};

use super::automation::{Automation, MonthlyMode, ScheduleRule, ScheduleUnit};

const ONE_SHOT_MISSED_RUN_GRACE_MS: i64 = 60_000;
/// A fixed calendar target that was just missed is treated as a stale model
/// calculation for up to thirty minutes. Beyond that it keeps the next-year
/// semantics of a five-field cron expression.
const ONE_SHOT_STALE_TARGET_WINDOW_MS: i64 = 30 * 60_000;
const CRON_SEARCH_DAYS: u32 = 366 * 12;

pub fn is_valid_cron_expr(expr: &str) -> bool {
    parse_cron(expr).is_ok()
}

pub fn validate_schedule_rule(rule: &ScheduleRule) -> Result<()> {
    if rule.interval == 0 {
        bail!("interval 必须是正整数");
    }
    if rule.unit == ScheduleUnit::Monthly && rule.interval > 1_200 {
        bail!("monthly interval 不能超过 1200");
    }
    if rule.hour > 23 {
        bail!("hour 必须是 0-23 的整数");
    }
    if rule.minute > 59 {
        bail!("minute 必须是 0-59 的整数");
    }
    if let Some(mode) = rule.monthly_mode
        && mode != MonthlyMode::Date
        && mode != MonthlyMode::Weekday
    {
        bail!("monthlyMode 不受支持");
    }
    if let Some(weekdays) = &rule.weekdays {
        if weekdays.is_empty() || weekdays.iter().any(|day| *day > 6) {
            bail!("weekdays 必须是 0-6 的非空整数数组");
        }
    }
    if rule.unit == ScheduleUnit::Weekly
        && !rule
            .weekdays
            .as_ref()
            .is_some_and(|weekdays| !weekdays.is_empty())
    {
        bail!("weekly 规则必须包含有效的 weekdays");
    }
    if rule.unit == ScheduleUnit::Monthly {
        if rule.monthly_mode == Some(MonthlyMode::Weekday)
            && !rule
                .weekdays
                .as_ref()
                .is_some_and(|weekdays| !weekdays.is_empty())
        {
            bail!("monthly weekday 规则必须包含有效的 weekdays");
        }
        if rule.monthly_mode != Some(MonthlyMode::Weekday)
            && !rule
                .month_days
                .as_ref()
                .is_some_and(|days| !days.is_empty())
        {
            bail!("monthly date 规则必须包含有效的 monthDays");
        }
    }
    if let Some(months) = &rule.months
        && (months.is_empty() || months.iter().any(|month| !(1..=12).contains(month)))
    {
        bail!("months 必须是 1-12 的非空整数数组");
    }
    if let Some(days) = &rule.month_days
        && (days.is_empty() || days.iter().any(|day| !(1..=31).contains(day)))
    {
        bail!("monthDays 必须是 1-31 的非空整数数组");
    }
    Ok(())
}

pub fn schedule_rule_definition(rule: &ScheduleRule) -> String {
    let mut weekdays = rule.weekdays.clone().unwrap_or_default();
    weekdays.sort_unstable();
    let mut month_days = rule.month_days.clone().unwrap_or_default();
    month_days.sort_unstable();
    let mut months = rule.months.clone().unwrap_or_default();
    months.sort_unstable();
    format!(
        "{}|{}|{}|{}|{weekdays:?}|{month_days:?}|{months:?}|{:?}",
        rule.unit.key(),
        rule.interval,
        rule.hour,
        rule.minute,
        rule.monthly_mode
    )
}

/// Build the one-shot schedule for "in N minutes". Cron is only a compatible
/// display value; `anchor_at` gives the exact host-clock instant.
pub fn build_relative_delay_schedule(delay_minutes: u32, from: i64) -> (String, ScheduleRule) {
    let target = from + (delay_minutes as i64) * 60_000;
    let date = Local
        .timestamp_millis_opt(target)
        .single()
        .unwrap_or_else(Local::now);
    (
        format!(
            "{} {} {} {} *",
            date.minute(),
            date.hour(),
            date.day(),
            date.month()
        ),
        ScheduleRule {
            unit: ScheduleUnit::Minute,
            interval: delay_minutes.max(1),
            hour: date.hour(),
            minute: date.minute(),
            anchor_at: from,
            ..ScheduleRule::default()
        },
    )
}

/// Parse the compatible cron fields needed by a long-interval carrier. Missing
/// or non-literal fields fall back to safe values derived from the anchor.
fn parse_carrier_fields(cron_expr: &str) -> CarrierFields {
    let parts = cron_expr.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 5 {
        return CarrierFields::default();
    }
    let single = |token: &str| -> Option<u32> {
        if token == "*" || token == "?" {
            return None;
        }
        token.parse::<u32>().ok()
    };
    let list = |token: &str| -> Option<Vec<u32>> {
        if token == "*" || token == "?" {
            return None;
        }
        let values = token
            .split(',')
            .filter_map(|piece| piece.parse::<u32>().ok())
            .collect::<Vec<_>>();
        (!values.is_empty()).then_some(values)
    };
    CarrierFields {
        minute: single(parts[0]),
        hour: single(parts[1]),
        month_days: list(parts[2]),
        months: list(parts[3]),
        weekdays: list(parts[4]),
    }
}

#[derive(Default)]
struct CarrierFields {
    minute: Option<u32>,
    hour: Option<u32>,
    month_days: Option<Vec<u32>>,
    months: Option<Vec<u32>>,
    weekdays: Option<Vec<u32>>,
}

pub fn build_interval_schedule_rule(
    unit: ScheduleUnit,
    interval: u32,
    cron_expr: &str,
    anchor_at: i64,
) -> ScheduleRule {
    let fields = parse_carrier_fields(cron_expr);
    let anchor = Local
        .timestamp_millis_opt(anchor_at)
        .single()
        .unwrap_or_else(Local::now);
    let minute = fields.minute.unwrap_or_else(|| anchor.minute());
    let hour = fields.hour.unwrap_or_else(|| anchor.hour());
    let month_days = fields.month_days.unwrap_or_else(|| vec![anchor.day()]);
    let months = fields.months.unwrap_or_else(|| vec![anchor.month()]);
    let weekdays = fields.weekdays.unwrap_or_else(|| vec![1]);
    match unit {
        ScheduleUnit::Minute => ScheduleRule {
            unit,
            interval: interval.max(1),
            hour: anchor.hour(),
            minute: anchor.minute(),
            anchor_at,
            ..ScheduleRule::default()
        },
        ScheduleUnit::Hourly => ScheduleRule {
            unit,
            interval: interval.max(1),
            hour: 0,
            minute,
            anchor_at,
            ..ScheduleRule::default()
        },
        ScheduleUnit::Daily => ScheduleRule {
            unit,
            interval: interval.max(1),
            hour,
            minute,
            anchor_at,
            ..ScheduleRule::default()
        },
        ScheduleUnit::Weekly => ScheduleRule {
            unit,
            interval: interval.max(1),
            hour,
            minute,
            anchor_at,
            weekdays: Some(weekdays),
            ..ScheduleRule::default()
        },
        ScheduleUnit::Monthly => ScheduleRule {
            unit,
            interval: interval.max(1),
            hour,
            minute,
            anchor_at,
            month_days: Some(month_days),
            monthly_mode: Some(MonthlyMode::Date),
            ..ScheduleRule::default()
        },
        ScheduleUnit::Yearly => ScheduleRule {
            unit,
            interval: interval.max(1),
            hour,
            minute,
            anchor_at,
            months: Some(months),
            month_days: Some(month_days),
            ..ScheduleRule::default()
        },
    }
}

/// Recognize the common `*/N * * * *` shape and anchor it at creation time so
/// the first run is N minutes after creation instead of the next wall-clock
/// multiple of N.
pub fn infer_minute_interval_schedule_rule(
    cron_expr: &str,
    anchor_at: i64,
) -> Option<ScheduleRule> {
    let parts = cron_expr.split_whitespace().collect::<Vec<_>>();
    if parts.len() != 5 {
        return None;
    }
    let interval = parts[0].strip_prefix("*/")?.parse::<u32>().ok()?;
    if interval == 0 || parts[1..].iter().any(|part| *part != "*") {
        return None;
    }
    let anchor = Local
        .timestamp_millis_opt(anchor_at)
        .single()
        .unwrap_or_else(Local::now);
    Some(ScheduleRule {
        unit: ScheduleUnit::Minute,
        interval,
        hour: anchor.hour(),
        minute: anchor.minute(),
        anchor_at,
        ..ScheduleRule::default()
    })
}

#[derive(Debug)]
struct CronSpec {
    minutes: Vec<u32>,
    hours: Vec<u32>,
    month_days: Vec<u32>,
    months: Vec<u32>,
    weekdays: Vec<u32>,
    /// Additional `weekday#nth` entries, e.g. the first Monday of a month.
    nth_weekdays: Vec<(u32, u32)>,
    dom_any: bool,
    dow_any: bool,
}

fn parse_cron(expr: &str) -> Result<CronSpec> {
    let parts = expr.split_whitespace().collect::<Vec<_>>();
    if parts.len() != 5 {
        bail!("cron 必须是五个字段：分 时 日 月 周");
    }
    let (minutes, _) = parse_field(parts[0], 0, 59, &[], false)?;
    let (hours, _) = parse_field(parts[1], 0, 23, &[], false)?;
    let (month_days, dom_any) = parse_field(parts[2], 1, 31, &[], false)?;
    let (months, _) = parse_field(
        parts[3],
        1,
        12,
        &[
            "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
        ],
        false,
    )?;
    let (weekdays, dow_any, nth_weekdays) = parse_dow(parts[4])?;
    if minutes.is_empty() || hours.is_empty() || month_days.is_empty() || months.is_empty() {
        bail!("cron 字段为空");
    }
    Ok(CronSpec {
        minutes,
        hours,
        month_days,
        months,
        weekdays,
        nth_weekdays,
        dom_any,
        dow_any,
    })
}

fn parse_dow(token: &str) -> Result<(Vec<u32>, bool, Vec<(u32, u32)>)> {
    const NAMES: &[&str] = &["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
    if token.contains('#') {
        let mut weekdays = Vec::new();
        let mut nth = Vec::new();
        for piece in token.split(',') {
            let (day, occurrence) = piece
                .split_once('#')
                .ok_or_else(|| anyhow::anyhow!("非法的星期 nth 表达式：{token}"))?;
            let day = parse_named_value(day, 0, 7, NAMES)? % 7;
            let occurrence = occurrence
                .parse::<u32>()
                .map_err(|_| anyhow::anyhow!("非法的星期序号：{occurrence}"))?;
            if !(1..=5).contains(&occurrence) {
                bail!("星期序号必须在 1-5 之间");
            }
            weekdays.push(day);
            nth.push((day, occurrence));
        }
        weekdays.sort_unstable();
        weekdays.dedup();
        return Ok((weekdays, false, nth));
    }
    let (weekdays, any) = parse_field(token, 0, 7, NAMES, true)?;
    let weekdays = weekdays
        .into_iter()
        .map(|day| day % 7)
        .collect::<Vec<u32>>();
    let mut weekdays = weekdays;
    weekdays.sort_unstable();
    weekdays.dedup();
    Ok((weekdays, any, Vec::new()))
}

fn parse_field(
    token: &str,
    min: u32,
    max: u32,
    names: &[&str],
    allow_sunday_seven: bool,
) -> Result<(Vec<u32>, bool)> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        bail!("cron 字段为空");
    }
    if trimmed == "*" || trimmed == "?" {
        let values = (min..=max).collect::<Vec<_>>();
        return Ok((values, true));
    }
    let mut values = Vec::new();
    let any = false;
    // Cron steps are bounded by each field's practical ceiling. ZCode's UI
    // uses 59 minutes, 24 hours, 31 days and 12 months; 24 is valid for an
    // hourly step even though the hour value itself stops at 23.
    let max_step = match (min, max) {
        (0, 59) => 59,
        (0, 23) => 24,
        (1, 31) => 31,
        (1, 12) => 12,
        (0, 7) => 7,
        _ => max.saturating_sub(min).saturating_add(1),
    };
    for piece in trimmed.split(',') {
        if piece.is_empty() {
            bail!("cron 字段包含空项");
        }
        let (base, step) = match piece.split_once('/') {
            Some((base, step)) => {
                let step = step
                    .parse::<u32>()
                    .map_err(|_| anyhow::anyhow!("非法的 cron 步长：{piece}"))?;
                if step == 0 || step > max_step {
                    bail!("非法的 cron 步长：{piece}");
                }
                (base, Some(step))
            }
            None => (piece, None),
        };
        let (start, end) = if base == "*" {
            (min, max)
        } else if let Some((left, right)) = base.split_once('-') {
            let left = parse_named_value(left, min, max, names)?;
            let right = parse_named_value(right, min, max, names)?;
            if left > right {
                bail!("cron 范围起点不能大于终点：{piece}");
            }
            (left, right)
        } else {
            let value = parse_named_value(base, min, max, names)?;
            match step {
                Some(_) => (value, max),
                None => (value, value),
            }
        };
        let step = step.unwrap_or(1);
        let mut value = start;
        while value <= end {
            values.push(value);
            value = value.saturating_add(step);
            if value == u32::MAX {
                break;
            }
        }
    }
    if allow_sunday_seven {
        // 7 is Sunday and must remain a valid single value even though it is
        // normalized later.
        values.sort_unstable();
        values.dedup();
    } else {
        values.sort_unstable();
        values.dedup();
    }
    if values.is_empty() {
        bail!("cron 字段没有有效值：{token}");
    }
    Ok((values, any))
}

fn parse_named_value(token: &str, min: u32, max: u32, names: &[&str]) -> Result<u32> {
    let token = token.trim();
    if !names.is_empty() {
        let upper = token.to_ascii_uppercase();
        if upper.len() >= 3
            && let Some(index) = names.iter().position(|name| name.starts_with(&upper[..3]))
        {
            let value = index as u32 + min;
            if value > max {
                bail!("cron 名称超出范围：{token}");
            }
            return Ok(value);
        }
    }
    let value = token
        .parse::<u32>()
        .map_err(|_| anyhow::anyhow!("非法的 cron 值：{token}"))?;
    if value < min || value > max {
        bail!("cron 值 {value} 超出范围 {min}-{max}");
    }
    Ok(value)
}

fn day_matches(spec: &CronSpec, date: NaiveDate) -> bool {
    let dom_ok = spec.month_days.contains(&date.day());
    let weekday = date.weekday().num_days_from_sunday();
    let normal_dow = spec.weekdays.contains(&weekday) && spec.nth_weekdays.is_empty();
    let nth_dow = spec
        .nth_weekdays
        .iter()
        .any(|(day, occurrence)| *day == weekday && (date.day() - 1) / 7 + 1 == *occurrence);
    let dow_ok = normal_dow || nth_dow;
    if spec.dom_any {
        return spec.dow_any || dow_ok;
    }
    if spec.dow_any {
        return dom_ok;
    }
    dom_ok || dow_ok
}

fn at_local(date: NaiveDate, hour: u32, minute: u32) -> Option<i64> {
    Local
        .with_ymd_and_hms(date.year(), date.month(), date.day(), hour, minute, 0)
        .earliest()
        .map(|date| date.timestamp_millis())
}

fn next_date(date: NaiveDate) -> Option<NaiveDate> {
    date.checked_add_days(Days::new(1))
}

pub fn compute_next_run_at(cron_expr: &str, from: i64) -> Option<i64> {
    let spec = parse_cron(cron_expr).ok()?;
    let from_date = Local.timestamp_millis_opt(from).single()?;
    let mut date = from_date.date_naive();
    for _ in 0..CRON_SEARCH_DAYS {
        if spec.months.contains(&date.month()) && day_matches(&spec, date) {
            let same_day = date == from_date.date_naive();
            let start_hour = if same_day { from_date.hour() } else { 0 };
            for hour in start_hour..=23 {
                if !spec.hours.contains(&hour) {
                    continue;
                }
                let start_minute = if same_day && hour == from_date.hour() {
                    from_date.minute().saturating_add(1)
                } else {
                    0
                };
                for minute in start_minute..=59 {
                    if !spec.minutes.contains(&minute) {
                        continue;
                    }
                    if let Some(candidate) = at_local(date, hour, minute)
                        && candidate > from
                    {
                        return Some(candidate);
                    }
                }
            }
        }
        date = next_date(date)?;
    }
    None
}

fn previous_within(cron_expr: &str, from: i64, window_minutes: i64) -> Option<i64> {
    let spec = parse_cron(cron_expr).ok()?;
    let mut current = Local.timestamp_millis_opt(from).single()?;
    current = current.with_second(0)?.with_nanosecond(0)?;
    for _ in 0..=window_minutes {
        if spec.months.contains(&current.month())
            && day_matches(&spec, current.date_naive())
            && spec.hours.contains(&current.hour())
            && spec.minutes.contains(&current.minute())
        {
            let candidate = at_local(current.date_naive(), current.hour(), current.minute())?;
            if candidate <= from {
                return Some(candidate);
            }
        }
        current = current.checked_sub_signed(chrono::Duration::minutes(1))?;
    }
    None
}

fn is_fixed_calendar_cron(expr: &str) -> bool {
    let parts = expr.split_whitespace().collect::<Vec<_>>();
    parts.len() == 5
        && parts[..4]
            .iter()
            .all(|part| part.chars().all(|ch| ch.is_ascii_digit()))
        && parts[4] == "*"
}

/// First-run calculation with ZCode's stale-target protection: a fixed
/// calendar one-shot whose target just passed is rejected instead of silently
/// rolling to next year. A target less than one minute old is treated as tool
/// latency and fires immediately.
pub fn compute_initial_next_run_at(
    cron_expr: &str,
    schedule_rule: Option<&ScheduleRule>,
    recurring: bool,
    from: i64,
) -> Result<Option<i64>> {
    let next = compute_automation_next_run_at(
        &Automation {
            cron_expr: cron_expr.to_string(),
            schedule_rule: schedule_rule.cloned(),
            ..Automation::default()
        },
        from,
    );
    if recurring || schedule_rule.is_some() || !is_fixed_calendar_cron(cron_expr) {
        return Ok(next);
    }
    let Some(previous) = previous_within(cron_expr, from, 31) else {
        return Ok(next);
    };
    let age = from.saturating_sub(previous);
    if age > ONE_SHOT_STALE_TARGET_WINDOW_MS {
        return Ok(next);
    }
    let rolled = next.is_none_or(|at| at.saturating_sub(from) > ONE_SHOT_STALE_TARGET_WINDOW_MS);
    if !rolled {
        return Ok(next);
    }
    if age < ONE_SHOT_MISSED_RUN_GRACE_MS {
        return Ok(Some(from));
    }
    let target = Local
        .timestamp_millis_opt(previous)
        .single()
        .map(|date| date.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| previous.to_string());
    bail!(
        "一次性定时任务的目标时间（{target}）已过去；相对时间请使用 delayMinutes，绝对时间请确认未来时刻后重试"
    )
}

pub fn compute_automation_next_run_at(automation: &Automation, from: i64) -> Option<i64> {
    automation.schedule_rule.as_ref().map_or_else(
        || compute_next_run_at(&automation.cron_expr, from),
        |rule| compute_schedule_rule_next_run_at(rule, from),
    )
}

pub fn compute_schedule_rule_next_run_at(rule: &ScheduleRule, from: i64) -> Option<i64> {
    let interval = rule.interval.max(1) as i64;
    let anchor = Local.timestamp_millis_opt(rule.anchor_at).single()?;
    match rule.unit {
        ScheduleUnit::Minute => {
            let step = interval * 60_000;
            let steps = ((from - rule.anchor_at).div_euclid(step) + 1).max(1);
            Some(rule.anchor_at + steps * step)
        }
        ScheduleUnit::Hourly => {
            let base = Local
                .with_ymd_and_hms(
                    anchor.year(),
                    anchor.month(),
                    anchor.day(),
                    anchor.hour(),
                    rule.minute,
                    0,
                )
                .earliest()?
                .timestamp_millis();
            let step = interval * 60 * 60_000;
            let steps = if from < base {
                0
            } else {
                ((from - base).div_euclid(step) + 1).max(0)
            };
            Some(base + steps * step)
        }
        ScheduleUnit::Daily => {
            for index in 0..36_600i64 {
                let date = anchor
                    .date_naive()
                    .checked_add_days(Days::new((index * interval) as u64))?;
                if let Some(candidate) = at_local(date, rule.hour, rule.minute)
                    && candidate > from
                {
                    return Some(candidate);
                }
            }
            None
        }
        ScheduleUnit::Weekly => {
            let anchor_monday = anchor.date_naive().checked_sub_days(Days::new(
                anchor.date_naive().weekday().num_days_from_monday() as u64,
            ))?;
            let mut weekdays = rule
                .weekdays
                .clone()
                .filter(|days| !days.is_empty())
                .unwrap_or_else(|| vec![1]);
            weekdays.sort_unstable();
            let mut week = 0i64;
            while week < 5_220 {
                for weekday in &weekdays {
                    let day_offset = ((*weekday + 6) % 7) as u64;
                    let date = anchor_monday
                        .checked_add_days(Days::new((week * 7) as u64 + day_offset))?;
                    if let Some(candidate) = at_local(date, rule.hour, rule.minute)
                        && candidate > from
                    {
                        return Some(candidate);
                    }
                }
                week += interval;
            }
            None
        }
        ScheduleUnit::Monthly => {
            let mut offset = 0u32;
            while offset <= 1_200 {
                let (year, month) = add_months(anchor.year(), anchor.month0(), offset);
                let dates = if rule.monthly_mode == Some(MonthlyMode::Weekday) {
                    let weekday = rule
                        .weekdays
                        .as_deref()
                        .and_then(|days| days.first())
                        .copied()
                        .unwrap_or(1);
                    first_weekday_of_month(year, month, weekday)
                        .into_iter()
                        .collect::<Vec<_>>()
                } else {
                    let mut days = rule
                        .month_days
                        .clone()
                        .filter(|days| !days.is_empty())
                        .unwrap_or_else(|| vec![1]);
                    days.sort_unstable();
                    days.into_iter()
                        .filter_map(|day| NaiveDate::from_ymd_opt(year, month + 1, day))
                        .collect()
                };
                for date in dates {
                    if let Some(candidate) = at_local(date, rule.hour, rule.minute)
                        && candidate > from
                    {
                        return Some(candidate);
                    }
                }
                offset += interval as u32;
            }
            None
        }
        ScheduleUnit::Yearly => {
            let target_month = rule
                .months
                .as_deref()
                .and_then(|months| months.first())
                .copied()
                .unwrap_or_else(|| anchor.month());
            let target_day = rule
                .month_days
                .as_deref()
                .and_then(|days| days.first())
                .copied()
                .unwrap_or_else(|| anchor.day());
            let mut offset = 0i64;
            while offset < 400 {
                let year = anchor.year() + offset as i32;
                if let Some(date) = NaiveDate::from_ymd_opt(year, target_month, target_day)
                    && let Some(candidate) = at_local(date, rule.hour, rule.minute)
                    && candidate > from
                {
                    return Some(candidate);
                }
                offset += interval;
            }
            None
        }
    }
}

fn add_months(year: i32, month0: u32, offset: u32) -> (i32, u32) {
    let total = (year as i64) * 12 + (month0 as i64) + (offset as i64);
    let next_year = total.div_euclid(12) as i32;
    let next_month = total.rem_euclid(12) as u32;
    (next_year, next_month)
}

fn first_weekday_of_month(year: i32, month0: u32, weekday: u32) -> Option<NaiveDate> {
    let first = NaiveDate::from_ymd_opt(year, month0 + 1, 1)?;
    let offset = (weekday as i64 - first.weekday().num_days_from_sunday() as i64).rem_euclid(7);
    first.checked_add_days(Days::new(offset as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local_ms(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, minute, 0)
            .single()
            .unwrap()
            .timestamp_millis()
    }

    fn rule(unit: ScheduleUnit, interval: u32, anchor: i64) -> ScheduleRule {
        ScheduleRule {
            unit,
            interval,
            hour: 9,
            minute: 30,
            anchor_at: anchor,
            ..ScheduleRule::default()
        }
    }

    #[test]
    fn cron_next_run_honors_local_calendar_fields() {
        let from = local_ms(2026, 5, 4, 8, 0);
        let next = compute_next_run_at("30 9 * * 1-5", from).unwrap();
        assert_eq!(next, local_ms(2026, 5, 4, 9, 30));
        let weekend = compute_next_run_at("0 9 * * 6,0", from).unwrap();
        assert_eq!(weekend, local_ms(2026, 5, 9, 9, 0));
    }

    #[test]
    fn cron_supports_lists_ranges_and_steps() {
        assert!(is_valid_cron_expr("*/20 8-18 * * 1-5"));
        assert!(is_valid_cron_expr("0 9 * JAN-MAR *"));
        assert!(is_valid_cron_expr("0 9 * * 1#1"));
        assert!(!is_valid_cron_expr("*/60 * * * *"));
        assert!(!is_valid_cron_expr("0 9 * *"));
    }

    #[test]
    fn nth_weekday_cron_finds_the_first_monday() {
        let from = local_ms(2026, 5, 1, 0, 0);
        let next = compute_next_run_at("0 9 * * 1#1", from).unwrap();
        assert_eq!(next, local_ms(2026, 5, 4, 9, 0));
    }

    #[test]
    fn minute_rules_anchor_on_the_creation_instant() {
        let anchor = local_ms(2026, 5, 4, 11, 46);
        let rule = rule(ScheduleUnit::Minute, 10, anchor);
        assert_eq!(
            compute_schedule_rule_next_run_at(&rule, anchor),
            Some(anchor + 10 * 60_000)
        );
        assert_eq!(
            compute_schedule_rule_next_run_at(&rule, anchor + 10 * 60_000 + 1),
            Some(anchor + 20 * 60_000)
        );
    }

    #[test]
    fn daily_rules_keep_the_requested_wall_clock_time() {
        let anchor = local_ms(2026, 5, 4, 12, 0);
        let rule = ScheduleRule {
            unit: ScheduleUnit::Daily,
            interval: 2,
            hour: 9,
            minute: 30,
            anchor_at: anchor,
            ..ScheduleRule::default()
        };
        assert_eq!(
            compute_schedule_rule_next_run_at(&rule, anchor),
            Some(local_ms(2026, 5, 6, 9, 30))
        );
    }

    #[test]
    fn weekly_rules_start_from_monday_and_support_multiple_days() {
        let anchor = local_ms(2026, 5, 6, 12, 0);
        let rule = ScheduleRule {
            unit: ScheduleUnit::Weekly,
            interval: 1,
            hour: 9,
            minute: 0,
            anchor_at: anchor,
            weekdays: Some(vec![1, 3]),
            ..ScheduleRule::default()
        };
        assert_eq!(
            compute_schedule_rule_next_run_at(&rule, anchor),
            Some(local_ms(2026, 5, 11, 9, 0))
        );
    }

    #[test]
    fn monthly_rules_support_dates_and_first_weekday() {
        let anchor = local_ms(2026, 5, 4, 12, 0);
        let mut rule = ScheduleRule {
            unit: ScheduleUnit::Monthly,
            interval: 1,
            hour: 9,
            minute: 0,
            anchor_at: anchor,
            month_days: Some(vec![31]),
            monthly_mode: Some(MonthlyMode::Date),
            ..ScheduleRule::default()
        };
        assert_eq!(
            compute_schedule_rule_next_run_at(&rule, anchor),
            Some(local_ms(2026, 5, 31, 9, 0))
        );
        rule.monthly_mode = Some(MonthlyMode::Weekday);
        rule.weekdays = Some(vec![1]);
        assert_eq!(
            compute_schedule_rule_next_run_at(&rule, anchor),
            Some(local_ms(2026, 6, 1, 9, 0))
        );
    }

    #[test]
    fn yearly_rules_skip_invalid_dates() {
        let anchor = local_ms(2026, 1, 1, 12, 0);
        let rule = ScheduleRule {
            unit: ScheduleUnit::Yearly,
            interval: 1,
            hour: 9,
            minute: 0,
            anchor_at: anchor,
            months: Some(vec![2]),
            month_days: Some(vec![29]),
            ..ScheduleRule::default()
        };
        assert_eq!(
            compute_schedule_rule_next_run_at(&rule, anchor),
            Some(local_ms(2028, 2, 29, 9, 0))
        );
    }

    #[test]
    fn carrier_normalizes_long_intervals_without_cron_ceilings() {
        let anchor = local_ms(2026, 5, 4, 12, 49);
        let rule = build_interval_schedule_rule(ScheduleUnit::Hourly, 31, "49 * * * *", anchor);
        assert_eq!(rule.interval, 31);
        assert_eq!(rule.minute, 49);
        let next = compute_schedule_rule_next_run_at(&rule, anchor).unwrap();
        assert_eq!(next, anchor + 31 * 60 * 60_000);
    }

    #[test]
    fn relative_delay_uses_the_host_clock_not_cron_alignment() {
        let anchor = local_ms(2026, 5, 4, 11, 46);
        let (cron, rule) = build_relative_delay_schedule(10, anchor);
        assert_eq!(cron, "56 11 4 5 *");
        assert_eq!(
            compute_schedule_rule_next_run_at(&rule, anchor),
            Some(anchor + 10 * 60_000)
        );
    }

    #[test]
    fn stale_fixed_calendar_one_shot_is_rejected_instead_of_rolling_a_year() {
        let from = local_ms(2026, 5, 4, 9, 15);
        let error = compute_initial_next_run_at("0 9 4 5 *", None, false, from).unwrap_err();
        assert!(format!("{error:#}").contains("目标时间"));
    }

    #[test]
    fn just_missed_fixed_calendar_one_shot_runs_immediately() {
        let from = local_ms(2026, 5, 4, 9, 0) + 30_000;
        let next = compute_initial_next_run_at("0 9 4 5 *", None, false, from).unwrap();
        assert_eq!(next, Some(from));
    }

    #[test]
    fn minute_interval_cron_is_inferred_and_anchored() {
        let anchor = local_ms(2026, 5, 4, 11, 46);
        let rule = infer_minute_interval_schedule_rule("*/10 * * * *", anchor).unwrap();
        assert_eq!(rule.interval, 10);
        assert_eq!(rule.anchor_at, anchor);
    }

    #[test]
    fn schedule_rule_validation_rejects_invalid_shapes() {
        assert!(validate_schedule_rule(&rule(ScheduleUnit::Daily, 0, 0)).is_err());
        assert!(
            validate_schedule_rule(&ScheduleRule {
                unit: ScheduleUnit::Weekly,
                interval: 1,
                hour: 9,
                minute: 0,
                anchor_at: 0,
                weekdays: None,
                ..ScheduleRule::default()
            })
            .is_err()
        );
    }
}
