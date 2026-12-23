//! Recurring prompt schedules. They run while the desktop application is open;
//! the scheduler stores everything in the agent configuration so a restart keeps
//! the plan.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::agent::config::{self, Schedule};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub fn list() -> Vec<Schedule> {
    let mut schedules = config::load_agent().schedules;
    schedules.sort_by_key(|schedule| schedule.next_run);
    schedules
}

pub fn create(
    name: &str,
    prompt: &str,
    every_minutes: u32,
    run_now: bool,
) -> anyhow::Result<Schedule> {
    let name = name.trim();
    let prompt = prompt.trim();
    if name.is_empty() {
        anyhow::bail!("名称不能为空");
    }
    if prompt.is_empty() {
        anyhow::bail!("prompt 不能为空");
    }
    let minutes = every_minutes.clamp(1, 10_080);
    let now = now();
    let mut agent = config::load_agent();
    let id = format!("sch-{now}-{}", agent.schedules.len() + 1);
    let schedule = Schedule {
        id: id.clone(),
        name: name.to_string(),
        prompt: prompt.to_string(),
        every_minutes: minutes,
        enabled: true,
        last_run: 0,
        next_run: if run_now {
            now
        } else {
            now + minutes as u64 * 60
        },
        created: now,
    };
    agent.schedules.push(schedule.clone());
    config::save_agent(&agent)?;
    Ok(schedule)
}

pub fn update(
    id: &str,
    name: Option<&str>,
    prompt: Option<&str>,
    every_minutes: Option<u32>,
    enabled: Option<bool>,
) -> anyhow::Result<Schedule> {
    let mut agent = config::load_agent();
    let schedule = agent
        .schedules
        .iter_mut()
        .find(|schedule| schedule.id == id)
        .ok_or_else(|| anyhow::anyhow!("找不到定时任务：{id}"))?;
    if let Some(name) = name.map(str::trim).filter(|value| !value.is_empty()) {
        schedule.name = name.to_string();
    }
    if let Some(prompt) = prompt.map(str::trim).filter(|value| !value.is_empty()) {
        schedule.prompt = prompt.to_string();
    }
    if let Some(minutes) = every_minutes {
        schedule.every_minutes = minutes.clamp(1, 10_080);
        schedule.next_run = now() + schedule.every_minutes as u64 * 60;
    }
    if let Some(enabled) = enabled {
        schedule.enabled = enabled;
        if enabled && schedule.next_run <= now() {
            schedule.next_run = now() + schedule.every_minutes as u64 * 60;
        }
    }
    let updated = schedule.clone();
    config::save_agent(&agent)?;
    Ok(updated)
}

pub fn delete(id: &str) -> anyhow::Result<bool> {
    let mut agent = config::load_agent();
    let before = agent.schedules.len();
    agent.schedules.retain(|schedule| schedule.id != id);
    let removed = agent.schedules.len() != before;
    if removed {
        config::save_agent(&agent)?;
    }
    Ok(removed)
}

/// Mark one schedule as run and compute its next occurrence.
pub fn mark_run(id: &str, at: u64) {
    let mut agent = config::load_agent();
    if let Some(schedule) = agent
        .schedules
        .iter_mut()
        .find(|schedule| schedule.id == id)
    {
        schedule.last_run = at;
        schedule.next_run = at + schedule.every_minutes.max(1) as u64 * 60;
        let _ = config::save_agent(&agent);
    }
}

/// The next enabled schedule whose time has arrived.
pub fn due(at: u64) -> Option<Schedule> {
    due_in(&list(), at)
}

pub fn due_in(schedules: &[Schedule], at: u64) -> Option<Schedule> {
    schedules
        .iter()
        .filter(|schedule| schedule.enabled && schedule.next_run > 0 && schedule.next_run <= at)
        .min_by_key(|schedule| schedule.next_run)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schedule(id: &str, next_run: u64, enabled: bool) -> Schedule {
        Schedule {
            id: id.into(),
            name: id.into(),
            prompt: "check".into(),
            every_minutes: 60,
            enabled,
            last_run: 0,
            next_run,
            created: 0,
        }
    }

    #[test]
    fn picks_the_earliest_enabled_due_schedule() {
        let schedules = vec![
            schedule("later", 300, true),
            schedule("due", 100, true),
            schedule("disabled", 50, false),
        ];
        assert_eq!(
            due_in(&schedules, 200).map(|item| item.id),
            Some("due".into())
        );
        assert!(due_in(&schedules, 40).is_none());
    }
}
