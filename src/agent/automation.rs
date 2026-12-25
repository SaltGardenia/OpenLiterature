//! Persistent scheduled automations, modelled on ZCode's cron automation
//! service.
//!
//! The product rules deliberately match ZCode's implementation:
//!
//! - five-field cron expressions in the user's local timezone;
//! - `delayMinutes` is resolved against the host's real clock and always
//!   creates a one-shot task;
//! - every "every N units" request is carried by an explicit [`ScheduleRule`]
//!   anchored at creation/update time, while cron is only a compatible display
//!   expression;
//! - finite tasks are completed after their scheduled dispatch count reaches
//!   the limit, and missed windows are skipped rather than replayed;
//! - at most [`AUTOMATION_CREATE_LIMIT`] definitions may be retained.
//!
//! Definitions and run history live in `<workspace>/config/automations.json`.
//! Operations are serialized by a process-wide lock because Agent tools write
//! from the background executor while the management page reads on the UI
//! thread.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, OnceLock},
};

use anyhow::{Context, Result, bail};
use chrono::TimeZone;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::agent::permissions::PermissionMode;

use super::automation_cron::{
    build_interval_schedule_rule, build_relative_delay_schedule, compute_automation_next_run_at,
    compute_initial_next_run_at, infer_minute_interval_schedule_rule, is_valid_cron_expr,
    schedule_rule_definition, validate_schedule_rule,
};

/// ZCode keeps at most twenty local automations, including completed and
/// paused definitions. The error text carries the stable code so the Agent and
/// UI can explain the limit instead of reporting a generic write failure.
pub const AUTOMATION_CREATE_LIMIT: usize = 20;
pub const AUTOMATION_CREATE_LIMIT_ERROR_CODE: &str = "AUTOMATION_CREATE_LIMIT_REACHED";

/// Dispatch retry backoff, matching ZCode.
pub const DISPATCH_RETRY_BASE_MS: i64 = 30_000;
pub const DISPATCH_RETRY_CAP_MS: i64 = 15 * 60_000;
pub const DISPATCH_MAX_ATTEMPTS: u32 = 5;
/// A scheduled window missed by more than this is treated as app shutdown or
/// sleep and skipped instead of replayed.
pub const MISFIRE_GRACE_MS: i64 = 5 * 60_000;
/// A claimed automation whose owner disappeared is recoverable after ten
/// minutes. A normal agent turn may take longer than that, so the app refreshes
/// the claim while a run is in progress.
pub const CLAIM_STALE_MS: i64 = 10 * 60_000;

pub fn now_ms() -> i64 {
    chrono::Local::now().timestamp_millis()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleUnit {
    #[default]
    Minute,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl ScheduleUnit {
    pub fn key(self) -> &'static str {
        match self {
            Self::Minute => "minute",
            Self::Hourly => "hourly",
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Minute => crate::i18n::tr!("分钟", "minutes"),
            Self::Hourly => crate::i18n::tr!("小时", "hours"),
            Self::Daily => crate::i18n::tr!("天", "days"),
            Self::Weekly => crate::i18n::tr!("周", "weeks"),
            Self::Monthly => crate::i18n::tr!("月", "months"),
            Self::Yearly => crate::i18n::tr!("年", "years"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonthlyMode {
    #[default]
    Date,
    Weekday,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScheduleRule {
    pub unit: ScheduleUnit,
    pub interval: u32,
    pub hour: u32,
    pub minute: u32,
    /// Anchor in Unix milliseconds. Minute intervals advance from this exact
    /// instant instead of aligning to wall-clock ticks.
    #[serde(alias = "anchor_at")]
    pub anchor_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weekdays: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none", alias = "month_days")]
    pub month_days: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub months: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none", alias = "monthly_mode")]
    pub monthly_mode: Option<MonthlyMode>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleStatus {
    #[default]
    Active,
    Completed,
    Failed,
    Paused,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DispatchStatus {
    #[default]
    Idle,
    Claimed,
    Dispatched,
    FailedToDispatch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    #[default]
    Schedule,
    Manual,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunDispatchStatus {
    #[default]
    Claimed,
    Dispatched,
    FailedToDispatch,
    Skipped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    #[default]
    Running,
    Succeeded,
    Failed,
    Stopped,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSelection {
    pub provider_id: String,
    pub model_id: String,
}

impl ModelSelection {
    pub fn is_valid(&self) -> bool {
        !self.provider_id.trim().is_empty() && !self.model_id.trim().is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Automation {
    pub automation_id: String,
    pub title: String,
    pub cron_expr: String,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_selection: Option<ModelSelection>,
    /// Permission mode used for dispatched runs. `None` follows the Agent's
    /// default workspace-write mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<PermissionMode>,
    /// A conversation-bound automation is created through CronCreate inside a
    /// chat; every fire appends to that conversation instead of opening a new
    /// one. Form-created automations leave this empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_conversation_id: Option<String>,
    pub recurring: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u32>,
    /// End of the selected local day, in Unix milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule_rule: Option<ScheduleRule>,
    pub run_count: u32,
    /// Scheduled dispatches only. Manual runs never consume a finite plan.
    pub scheduled_run_count: u32,
    pub enabled: bool,
    pub lifecycle_status: LifecycleStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_run_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<i64>,
    pub dispatch_status: DispatchStatus,
    pub dispatch_attempts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Single-flight claim. Persisted so a crash can be recovered, but never
    /// shown as part of the task definition.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claimed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Default for Automation {
    fn default() -> Self {
        Self {
            automation_id: String::new(),
            title: String::new(),
            cron_expr: String::new(),
            prompt: String::new(),
            model_selection: None,
            mode: None,
            target_conversation_id: None,
            recurring: true,
            max_runs: None,
            end_at: None,
            schedule_rule: None,
            run_count: 0,
            scheduled_run_count: 0,
            enabled: true,
            lifecycle_status: LifecycleStatus::Active,
            next_run_at: None,
            last_run_at: None,
            dispatch_status: DispatchStatus::Idle,
            dispatch_attempts: 0,
            retry_at: None,
            last_error: None,
            running: false,
            claimed_at: None,
            created_at: 0,
            updated_at: 0,
        }
    }
}

impl Automation {
    pub fn is_one_shot(&self) -> bool {
        !self.recurring && self.max_runs.unwrap_or(1) <= 1
    }

    pub fn status_kind(&self) -> LifecycleStatus {
        if self.lifecycle_status == LifecycleStatus::Failed {
            LifecycleStatus::Failed
        } else if self.lifecycle_status == LifecycleStatus::Completed {
            LifecycleStatus::Completed
        } else if self.lifecycle_status == LifecycleStatus::Paused || !self.enabled {
            LifecycleStatus::Paused
        } else {
            LifecycleStatus::Active
        }
    }

    pub fn has_failure_state(&self) -> bool {
        self.lifecycle_status == LifecycleStatus::Failed
            || self.dispatch_status == DispatchStatus::FailedToDispatch
            || self
                .last_error
                .as_deref()
                .is_some_and(|error| !error.trim().is_empty())
    }

    pub fn target_conversation(&self) -> Option<&str> {
        self.target_conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutomationRun {
    pub run_id: String,
    pub automation_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_at: Option<i64>,
    pub trigger: Trigger,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_selection: Option<ModelSelection>,
    pub dispatch_status: RunDispatchStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<RunOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub attempts: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationStore {
    pub automations: Vec<Automation>,
    pub runs: Vec<AutomationRun>,
}

/// Fields accepted when creating an automation, mirroring ZCode's
/// `CronCreate` contract. `model_selection` and `mode` are injected by the
/// Agent runtime and cannot be chosen by the model.
#[derive(Clone, Debug, Default)]
pub struct CreateAutomation {
    pub title: String,
    pub cron: Option<String>,
    pub prompt: String,
    pub delay_minutes: Option<u32>,
    pub recurring: Option<bool>,
    pub max_runs: Option<u32>,
    pub end_at: Option<i64>,
    pub schedule_rule: Option<ScheduleRule>,
    pub interval_unit: Option<ScheduleUnit>,
    pub interval: Option<u32>,
    pub model_selection: Option<ModelSelection>,
    pub mode: Option<PermissionMode>,
    pub target_conversation_id: Option<String>,
}

/// Update fields use a double option for values whose absence means "keep":
/// `None` keeps, `Some(None)` clears, `Some(Some(value))` replaces.
#[derive(Clone, Debug, Default)]
pub struct UpdateAutomation {
    pub title: Option<String>,
    pub cron: Option<String>,
    pub prompt: Option<String>,
    pub model_selection: Option<Option<ModelSelection>>,
    pub mode: Option<Option<PermissionMode>>,
    pub recurring: Option<bool>,
    pub max_runs: Option<Option<u32>>,
    pub end_at: Option<Option<i64>>,
    pub schedule_rule: Option<Option<ScheduleRule>>,
    pub interval_unit: Option<ScheduleUnit>,
    pub interval: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct DispatchRequest {
    pub automation_id: String,
    pub run_id: String,
    pub title: String,
    pub prompt: String,
    pub target_conversation_id: Option<String>,
    pub model_selection: Option<ModelSelection>,
    pub mode: Option<PermissionMode>,
    pub trigger: Trigger,
}

static STORE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn store_guard() -> MutexGuard<'static, ()> {
    STORE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn store_path(root: &Path) -> PathBuf {
    crate::config::workspace_automations_path(root)
}

fn load_store_locked(root: &Path) -> Result<AutomationStore> {
    let path = store_path(root);
    match fs::read_to_string(&path) {
        Ok(text) => {
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut store = AutomationStore::default();
            if migrate_legacy_schedules(root, &mut store)? {
                save_store_locked(root, &store)?;
            }
            Ok(store)
        }
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn save_store_locked(root: &Path, store: &AutomationStore) -> Result<()> {
    let path = store_path(root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(store)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text).with_context(|| format!("writing {}", temporary.display()))?;
    // Windows refuses to rename over an existing file.
    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(&path).with_context(|| format!("replacing {}", path.display()))?;
    }
    fs::rename(&temporary, &path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

fn with_store<T>(root: &Path, change: impl FnOnce(&mut AutomationStore) -> Result<T>) -> Result<T> {
    let _guard = store_guard();
    let mut store = load_store_locked(root)?;
    let result = change(&mut store)?;
    save_store_locked(root, &store)?;
    Ok(result)
}

fn read_store<T>(root: &Path, read: impl FnOnce(&AutomationStore) -> Result<T>) -> Result<T> {
    let _guard = store_guard();
    let store = load_store_locked(root)?;
    read(&store)
}

#[derive(Default, Deserialize)]
struct LegacyWorkspace {
    #[serde(default)]
    agent: LegacyAgent,
}

#[derive(Default, Deserialize)]
struct LegacyAgent {
    #[serde(default)]
    schedules: Vec<LegacySchedule>,
}

#[derive(Default, Deserialize)]
struct LegacySchedule {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    every_minutes: u32,
    #[serde(default = "legacy_enabled")]
    enabled: bool,
    #[serde(default)]
    last_run: u64,
    #[serde(default)]
    next_run: u64,
    #[serde(default)]
    created: u64,
}

fn legacy_enabled() -> bool {
    true
}

/// Convert the earlier simple `every_minutes` schedules the first time this
/// workspace is opened with the new automation store. Conversion is one-shot:
/// deleting the resulting automation must not resurrect it.
fn migrate_legacy_schedules(root: &Path, store: &mut AutomationStore) -> Result<bool> {
    let path = crate::config::workspace_config_path(root);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let config: LegacyWorkspace = match serde_json::from_str(&text) {
        Ok(config) => config,
        Err(_) => return Ok(false),
    };
    let now = now_ms();
    let mut changed = false;
    for schedule in config
        .agent
        .schedules
        .into_iter()
        .take(AUTOMATION_CREATE_LIMIT)
    {
        let title = schedule.name.trim();
        let prompt = schedule.prompt.trim();
        if title.is_empty() || prompt.is_empty() {
            continue;
        }
        let interval = schedule.every_minutes.clamp(1, 10_080);
        let anchor_at = if schedule.created > 0 {
            (schedule.created as i64) * 1_000
        } else {
            now
        };
        let anchor = chrono::Local
            .timestamp_millis_opt(anchor_at)
            .single()
            .unwrap_or_else(chrono::Local::now);
        let rule = ScheduleRule {
            unit: ScheduleUnit::Minute,
            interval,
            hour: chrono::Timelike::hour(&anchor),
            minute: chrono::Timelike::minute(&anchor),
            anchor_at,
            ..ScheduleRule::default()
        };
        let next_run_at = if schedule.enabled {
            let scheduled = (schedule.next_run as i64) * 1_000;
            if scheduled > now {
                Some(scheduled)
            } else {
                compute_automation_next_run_at(
                    &Automation {
                        cron_expr: "*/1 * * * *".into(),
                        schedule_rule: Some(rule.clone()),
                        ..Automation::default()
                    },
                    now,
                )
            }
        } else {
            None
        };
        store.automations.push(Automation {
            automation_id: format!("automation-{}", Uuid::new_v4()),
            title: title.to_string(),
            cron_expr: format!("*/{} * * * *", interval.min(59).max(1)),
            prompt: prompt.to_string(),
            recurring: true,
            enabled: schedule.enabled,
            lifecycle_status: if schedule.enabled {
                LifecycleStatus::Active
            } else {
                LifecycleStatus::Paused
            },
            next_run_at,
            last_run_at: (schedule.last_run > 0).then_some((schedule.last_run as i64) * 1_000),
            schedule_rule: Some(rule),
            created_at: if anchor_at > 0 { anchor_at } else { now },
            updated_at: now,
            ..Automation::default()
        });
        changed = true;
    }
    Ok(changed)
}

pub fn list(root: &Path) -> Result<Vec<Automation>> {
    read_store(root, |store| {
        let mut automations = store.automations.clone();
        automations.sort_by(|left, right| right.created_at.cmp(&left.created_at));
        Ok(automations)
    })
}

pub fn get(root: &Path, id: &str) -> Result<Option<Automation>> {
    read_store(root, |store| {
        Ok(store
            .automations
            .iter()
            .find(|automation| automation.automation_id == id)
            .cloned())
    })
}

fn assert_carrier(
    unit: Option<ScheduleUnit>,
    interval: Option<u32>,
    relative_delay: bool,
    has_schedule_rule: bool,
    recurring: Option<bool>,
    max_runs: Option<u32>,
) -> Result<()> {
    if unit.is_some() != interval.is_some() {
        bail!("intervalUnit 与 interval 必须同时提交或同时省略");
    }
    if let Some(interval) = interval
        && !(1..=200).contains(&interval)
    {
        bail!("interval 必须是 1-200 的整数");
    }
    if unit.is_some() && relative_delay {
        bail!("intervalUnit 是周期 carrier，不能与一次性 delayMinutes 同时提交");
    }
    if unit.is_some() && has_schedule_rule {
        bail!("intervalUnit carrier 不能与直传 scheduleRule 同时提交");
    }
    if unit.is_some() && recurring == Some(false) {
        bail!("intervalUnit carrier 必须使用 recurring=true");
    }
    if unit.is_some() && max_runs.is_some() {
        bail!("intervalUnit carrier 不能与有限 maxRuns 同时提交");
    }
    Ok(())
}

pub fn create(root: &Path, params: CreateAutomation) -> Result<Automation> {
    let now = now_ms();
    let title = params.title.trim();
    let prompt = params.prompt.trim();
    if title.is_empty() {
        bail!("任务标题不能为空");
    }
    if prompt.is_empty() {
        bail!("任务提示词不能为空");
    }
    if let Some(delay) = params.delay_minutes {
        if !(1..=525_600).contains(&delay) {
            bail!("delayMinutes 必须是 1-525600 的整数");
        }
        if params.recurring == Some(true) {
            bail!("相对延迟任务必须设置 recurring=false");
        }
        if params.max_runs.is_some() {
            bail!("相对延迟任务固定只运行一次，不能设置 maxRuns");
        }
        if params.schedule_rule.is_some() {
            bail!("不能同时提交 delayMinutes 和 scheduleRule");
        }
        if params
            .cron
            .as_deref()
            .is_some_and(|cron| !cron.trim().is_empty())
        {
            bail!("相对延迟任务必须省略 cron，由宿主按真实时钟计算");
        }
    }
    assert_carrier(
        params.interval_unit,
        params.interval,
        params.delay_minutes.is_some(),
        params.schedule_rule.is_some(),
        params.recurring,
        params.max_runs,
    )?;
    if let Some(selection) = &params.model_selection {
        if !selection.is_valid() {
            bail!("modelSelection 必须包含 providerId 和 modelId");
        }
    }
    if let Some(max_runs) = params.max_runs
        && (max_runs == 0 || params.recurring.unwrap_or(true))
    {
        bail!("maxRuns 只能用于 recurring=false 的正整数次数");
    }

    let mut cron_expr = params
        .cron
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let mut schedule_rule = params.schedule_rule.clone();
    let mut recurring = params.recurring.unwrap_or(true);
    let mut max_runs = params.max_runs;
    if let Some(delay) = params.delay_minutes {
        let (cron, rule) = build_relative_delay_schedule(delay, now);
        cron_expr = Some(cron);
        schedule_rule = Some(rule);
        recurring = false;
        max_runs = None;
    }
    if let (Some(unit), Some(interval)) = (params.interval_unit, params.interval) {
        let cron = cron_expr
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("intervalUnit 需要同时提供兼容 cron 表达式"))?;
        schedule_rule = Some(build_interval_schedule_rule(unit, interval, cron, now));
        recurring = true;
        max_runs = None;
    }
    let cron_expr =
        cron_expr.ok_or_else(|| anyhow::anyhow!("未提供 cron 表达式，也没有 delayMinutes"))?;
    if !is_valid_cron_expr(&cron_expr) {
        bail!("非法的 cron 表达式：{cron_expr}");
    }
    if let Some(rule) = &schedule_rule {
        validate_schedule_rule(rule)?;
    }
    // Standard `*/N` cron aligns to wall-clock ticks. ZCode anchors the first
    // run at the real creation time, so infer a minute rule for this common
    // shape even when the caller did not supply one.
    let schedule_rule = match schedule_rule {
        Some(mut rule) => {
            rule.anchor_at = now;
            Some(rule)
        }
        None => infer_minute_interval_schedule_rule(&cron_expr, now),
    };
    let next_run_at =
        compute_initial_next_run_at(&cron_expr, schedule_rule.as_ref(), recurring, now)?;
    let ended_before_first_run = params
        .end_at
        .is_some_and(|end| next_run_at.unwrap_or(i64::MAX) > end);
    let lifecycle_status = if ended_before_first_run {
        LifecycleStatus::Completed
    } else {
        LifecycleStatus::Active
    };
    let automation = Automation {
        automation_id: format!("automation-{}", Uuid::new_v4()),
        title: title.to_string(),
        cron_expr,
        prompt: prompt.to_string(),
        model_selection: params.model_selection,
        mode: params.mode,
        target_conversation_id: params
            .target_conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(ToOwned::to_owned),
        recurring,
        max_runs,
        end_at: params.end_at,
        schedule_rule,
        enabled: lifecycle_status == LifecycleStatus::Active,
        lifecycle_status,
        next_run_at: if ended_before_first_run {
            None
        } else {
            next_run_at
        },
        created_at: now,
        updated_at: now,
        ..Automation::default()
    };
    with_store(root, |store| {
        if store.automations.len() >= AUTOMATION_CREATE_LIMIT {
            bail!(
                "[{AUTOMATION_CREATE_LIMIT_ERROR_CODE}] 最多保留 {AUTOMATION_CREATE_LIMIT} 个自动化任务；请先删除一个已有任务。"
            );
        }
        store.automations.push(automation.clone());
        Ok(())
    })?;
    Ok(automation)
}

pub fn update(root: &Path, id: &str, params: UpdateAutomation) -> Result<Option<Automation>> {
    with_store(root, |store| {
        let Some(index) = store
            .automations
            .iter()
            .position(|automation| automation.automation_id == id)
        else {
            return Ok(None);
        };
        let existing = store.automations[index].clone();
        if let Some(title) = params.title.as_deref() {
            if title.trim().is_empty() {
                bail!("任务标题不能为空");
            }
        }
        if let Some(prompt) = params.prompt.as_deref() {
            if prompt.trim().is_empty() {
                bail!("任务提示词不能为空");
            }
        }
        if let Some(Some(selection)) = &params.model_selection {
            if !selection.is_valid() {
                bail!("modelSelection 必须包含 providerId 和 modelId");
            }
        }
        if let Some(Some(rule)) = &params.schedule_rule {
            validate_schedule_rule(rule)?;
        }
        let interval_unit = params.interval_unit;
        let interval = params.interval;
        let direct_rule = params.schedule_rule.clone();
        assert_carrier(
            interval_unit,
            interval,
            false,
            direct_rule.is_some(),
            params.recurring,
            params.max_runs.clone().flatten(),
        )?;
        let has_carrier = interval_unit.is_some() && interval.is_some();
        let has_direct_rule = direct_rule.is_some();
        if !has_carrier && params.max_runs == Some(None) && params.recurring != Some(true) {
            bail!("清空 maxRuns 时必须在同一次更新中设置 recurring=true");
        }
        let next_recurring = if has_carrier {
            true
        } else {
            params.recurring.unwrap_or(existing.recurring)
        };
        if params.max_runs.clone().flatten() == Some(0) {
            bail!("maxRuns 必须是正整数");
        }
        if next_recurring && params.max_runs.clone().flatten().is_some() {
            bail!("无限循环任务不能设置有限次数 maxRuns");
        }

        let updated_at = now_ms();
        if let Some(cron) = params.cron.as_deref()
            && !is_valid_cron_expr(cron)
        {
            bail!("非法的 cron 表达式：{cron}");
        }
        let cron_changed = params
            .cron
            .as_deref()
            .is_some_and(|cron| cron.trim() != existing.cron_expr);
        let effective_cron = params
            .cron
            .as_deref()
            .map(str::trim)
            .filter(|cron| !cron.is_empty())
            .unwrap_or(&existing.cron_expr)
            .to_string();
        let carrier_rule = if let (Some(unit), Some(interval)) = (interval_unit, interval) {
            Some(build_interval_schedule_rule(
                unit,
                interval,
                &effective_cron,
                updated_at,
            ))
        } else {
            None
        };
        let explicit_rule = if let Some(rule) = &carrier_rule {
            Some(Some(rule.clone()))
        } else {
            direct_rule.clone()
        };
        if let Some(Some(rule)) = &explicit_rule {
            validate_schedule_rule(rule)?;
        }
        let explicit_rule = explicit_rule.map(|rule| {
            rule.map(|mut rule| {
                if let Some(current) = &existing.schedule_rule
                    && schedule_rule_definition(current) == schedule_rule_definition(&rule)
                {
                    rule.anchor_at = current.anchor_at;
                } else {
                    rule.anchor_at = updated_at;
                }
                rule
            })
        });
        let inferred_rule = if cron_changed && explicit_rule.is_none() {
            infer_minute_interval_schedule_rule(&effective_cron, updated_at)
        } else {
            None
        };
        let effective_rule = match &explicit_rule {
            Some(rule) => rule.clone(),
            None if cron_changed => inferred_rule,
            None => existing.schedule_rule.clone(),
        };
        let mut recompute_next = cron_changed || params.end_at.is_some() || explicit_rule.is_some();
        let mut next_run_at = None;
        if recompute_next {
            next_run_at = compute_automation_next_run_at(
                &Automation {
                    cron_expr: effective_cron.clone(),
                    schedule_rule: effective_rule.clone(),
                    ..Automation::default()
                },
                updated_at,
            );
        }

        let effective_end_at = match &params.end_at {
            Some(value) => *value,
            None => existing.end_at,
        };
        let mut lifecycle_status = existing.lifecycle_status;
        let candidate_next = next_run_at.or(existing.next_run_at);
        if effective_end_at.is_some_and(|end| candidate_next.unwrap_or(i64::MAX) > end) {
            next_run_at = None;
            lifecycle_status = LifecycleStatus::Completed;
        } else if params.end_at.is_some()
            && matches!(
                existing.lifecycle_status,
                LifecycleStatus::Completed | LifecycleStatus::Failed
            )
        {
            lifecycle_status = LifecycleStatus::Active;
        }

        if params.recurring.is_some() || params.max_runs.is_some() {
            let next_max_runs = match &params.max_runs {
                Some(value) => *value,
                None => existing.max_runs,
            };
            let scheduled_count = existing.scheduled_run_count;
            let reached_max = !next_recurring && scheduled_count >= next_max_runs.unwrap_or(1);
            if reached_max {
                lifecycle_status = LifecycleStatus::Completed;
            } else if matches!(
                lifecycle_status,
                LifecycleStatus::Completed | LifecycleStatus::Failed
            ) {
                lifecycle_status = LifecycleStatus::Active;
                if next_run_at.is_none() {
                    recompute_next = true;
                    next_run_at = compute_automation_next_run_at(
                        &Automation {
                            cron_expr: effective_cron.clone(),
                            schedule_rule: effective_rule.clone(),
                            ..Automation::default()
                        },
                        updated_at,
                    );
                }
            }
        }

        let automation = &mut store.automations[index];
        if let Some(title) = params.title {
            automation.title = title.trim().to_string();
        }
        if let Some(prompt) = params.prompt {
            automation.prompt = prompt.trim().to_string();
        }
        automation.cron_expr = effective_cron;
        automation.recurring = next_recurring;
        if params.max_runs.is_some() {
            automation.max_runs = params.max_runs.clone().flatten();
        } else if next_recurring
            && (params.recurring == Some(true) || automation.max_runs.is_some())
        {
            automation.max_runs = None;
        }
        if params.end_at.is_some() {
            automation.end_at = params.end_at.clone().flatten();
        }
        if has_direct_rule || has_carrier || cron_changed {
            automation.schedule_rule = effective_rule;
        }
        if params.model_selection.is_some() {
            automation.model_selection = params.model_selection.clone().flatten();
        }
        if params.mode.is_some() {
            automation.mode = params.mode.clone().flatten();
        }
        if lifecycle_status != existing.lifecycle_status {
            automation.enabled = lifecycle_status == LifecycleStatus::Active;
        }
        if lifecycle_status == LifecycleStatus::Completed {
            automation.next_run_at = None;
            automation.retry_at = None;
            automation.enabled = false;
        } else if recompute_next || next_run_at.is_some() {
            automation.next_run_at = next_run_at;
        }
        automation.lifecycle_status = lifecycle_status;
        automation.dispatch_attempts = 0;
        automation.retry_at = None;
        automation.dispatch_status = DispatchStatus::Idle;
        automation.updated_at = updated_at;
        Ok(Some(automation.clone()))
    })
}

pub fn delete(root: &Path, id: &str) -> Result<bool> {
    with_store(root, |store| {
        let before = store.automations.len();
        store
            .automations
            .retain(|automation| automation.automation_id != id);
        let removed = before != store.automations.len();
        if removed {
            store.runs.retain(|run| run.automation_id != id);
        }
        Ok(removed)
    })
}

/// Pause/resume from the management page. `paused` is only a dispatch gate;
/// the next planned time is retained so resuming does not lose the cadence.
pub fn set_enabled(root: &Path, id: &str, enabled: bool) -> Result<()> {
    with_store(root, |store| {
        if let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == id)
        {
            automation.enabled = enabled;
            automation.lifecycle_status = if enabled {
                LifecycleStatus::Active
            } else {
                LifecycleStatus::Paused
            };
            automation.updated_at = now_ms();
        }
        Ok(())
    })
}

/// CronPauseSelf: only an active, enabled task can pause itself.
pub fn pause(root: &Path, id: &str) -> Result<bool> {
    with_store(root, |store| {
        let now = now_ms();
        let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == id)
        else {
            return Ok(false);
        };
        if automation.lifecycle_status != LifecycleStatus::Active || !automation.enabled {
            return Ok(false);
        }
        automation.enabled = false;
        automation.lifecycle_status = LifecycleStatus::Paused;
        automation.updated_at = now;
        Ok(true)
    })
}

/// A failed task can be restarted. Completed tasks are terminal and must not be
/// revived by this path.
pub fn restart(root: &Path, id: &str) -> Result<()> {
    with_store(root, |store| {
        let now = now_ms();
        let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == id)
        else {
            return Ok(());
        };
        if automation.lifecycle_status != LifecycleStatus::Failed {
            return Ok(());
        }
        automation.lifecycle_status = LifecycleStatus::Active;
        automation.enabled = true;
        automation.run_count = 0;
        automation.scheduled_run_count = 0;
        automation.dispatch_attempts = 0;
        automation.retry_at = None;
        automation.dispatch_status = DispatchStatus::Idle;
        automation.running = false;
        automation.claimed_at = None;
        automation.last_error = None;
        automation.next_run_at = compute_automation_next_run_at(automation, now);
        automation.updated_at = now;
        Ok(())
    })
}

/// Queue an immediate run. It does not change the cron plan, lifecycle or
/// finite run count. The scheduler claims the row on its next tick.
pub fn run_now(root: &Path, id: &str) -> Result<Option<(Automation, AutomationRun)>> {
    with_store(root, |store| {
        let now = now_ms();
        let Some(automation) = store
            .automations
            .iter()
            .find(|automation| automation.automation_id == id)
            .cloned()
        else {
            return Ok(None);
        };
        if automation.running
            || store.runs.iter().any(|run| {
                run.automation_id == id
                    && run.trigger == Trigger::Manual
                    && run.dispatch_status == RunDispatchStatus::Claimed
            })
        {
            return Ok(None);
        }
        let run = AutomationRun {
            run_id: format!("{}:manual:{}", id, Uuid::new_v4()),
            automation_id: id.to_string(),
            scheduled_at: Some(now),
            trigger: Trigger::Manual,
            model_selection: automation.model_selection.clone(),
            dispatch_status: RunDispatchStatus::Claimed,
            outcome: None,
            session_id: None,
            error: None,
            // Zero means "not yet claimed by the runner"; the scheduler moves
            // it to one atomically. This also lets a crash before dispatch be
            // recovered without waiting for the stale-claim window.
            attempts: 0,
            created_at: now,
            updated_at: now,
        };
        store.runs.push(run.clone());
        Ok(Some((automation, run)))
    })
}

pub fn list_runs(root: &Path, id: &str) -> Result<Vec<AutomationRun>> {
    read_store(root, |store| {
        let mut runs = store
            .runs
            .iter()
            .filter(|run| run.automation_id == id)
            .cloned()
            .collect::<Vec<_>>();
        runs.sort_by(|left, right| right.created_at.cmp(&left.created_at));
        Ok(runs)
    })
}

pub fn delete_run(root: &Path, run_id: &str) -> Result<()> {
    with_store(root, |store| {
        store.runs.retain(|run| run.run_id != run_id);
        Ok(())
    })
}

// ---------------------------------------------------------------------------
// Scheduler state machine

pub fn resolve_scheduled_at(automation: &Automation, now: i64) -> i64 {
    automation
        .next_run_at
        .or(automation.retry_at)
        .unwrap_or(now)
}

pub fn schedule_run_id(automation_id: &str, scheduled_at: i64) -> String {
    format!("{automation_id}:{scheduled_at}")
}

/// Atomically claim due tasks. Expired end dates are completed first, then
/// stale claims are recovered, then at most `limit` due tasks are marked
/// running. Only one is normally used so the single Agent transcript is never
/// asked to run two automations at once.
pub fn claim_due(root: &Path, now: i64, limit: usize) -> Result<Vec<Automation>> {
    with_store(root, |store| {
        let stale = now - CLAIM_STALE_MS;
        for automation in &mut store.automations {
            if automation.enabled && automation.end_at.is_some_and(|end_at| end_at < now) {
                automation.lifecycle_status = LifecycleStatus::Completed;
                automation.enabled = false;
                automation.next_run_at = None;
                automation.retry_at = None;
                automation.running = false;
                automation.claimed_at = None;
                automation.updated_at = now;
            }
            if automation.running && automation.claimed_at.is_some_and(|at| at <= stale) {
                automation.running = false;
                automation.claimed_at = None;
            }
        }
        let due = store
            .automations
            .iter()
            .enumerate()
            .filter(|(_, automation)| {
                automation.enabled
                    && !automation.running
                    && ((automation.retry_at.is_some_and(|at| at <= now))
                        || (automation.retry_at.is_none()
                            && automation.next_run_at.is_some_and(|at| at <= now)))
            })
            .map(|(index, _)| index)
            .take(limit.max(1))
            .collect::<Vec<_>>();
        let mut claimed = Vec::new();
        for index in due {
            let automation = &mut store.automations[index];
            automation.running = true;
            automation.claimed_at = Some(now);
            automation.dispatch_status = DispatchStatus::Claimed;
            automation.updated_at = now;
            claimed.push(automation.clone());
        }
        Ok(claimed)
    })
}

pub fn claim_manual_run(root: &Path, now: i64) -> Result<Option<(Automation, AutomationRun)>> {
    with_store(root, |store| {
        let stale = now - CLAIM_STALE_MS;
        for automation in &mut store.automations {
            if automation.running && automation.claimed_at.is_some_and(|at| at <= stale) {
                automation.running = false;
                automation.claimed_at = None;
            }
        }
        // A manual run whose owner disappeared after dispatch is no longer
        // running. Close it so the history does not stay "running" forever.
        for run in &mut store.runs {
            if run.trigger == Trigger::Manual
                && run.dispatch_status == RunDispatchStatus::Dispatched
                && run.outcome.is_none()
                && !store.automations.iter().any(|automation| {
                    automation.automation_id == run.automation_id && automation.running
                })
            {
                run.outcome = Some(RunOutcome::Stopped);
                run.error = Some("app_closed_during_run".into());
                run.updated_at = now;
            }
        }
        let Some(run_index) = store.runs.iter().position(|run| {
            run.trigger == Trigger::Manual
                && run.dispatch_status == RunDispatchStatus::Claimed
                && (run.attempts == 0 || run.updated_at <= stale)
                && store.automations.iter().any(|automation| {
                    automation.automation_id == run.automation_id && !automation.running
                })
        }) else {
            return Ok(None);
        };
        let automation_id = store.runs[run_index].automation_id.clone();
        let Some(automation_index) = store
            .automations
            .iter()
            .position(|automation| automation.automation_id == automation_id)
        else {
            return Ok(None);
        };
        {
            let automation = &mut store.automations[automation_index];
            automation.running = true;
            automation.claimed_at = Some(now);
            automation.updated_at = now;
        }
        {
            let run = &mut store.runs[run_index];
            run.attempts = 1;
            run.updated_at = now;
        }
        Ok(Some((
            store.automations[automation_index].clone(),
            store.runs[run_index].clone(),
        )))
    })
}

pub fn upsert_run_claimed(root: &Path, run: &AutomationRun) -> Result<()> {
    with_store(root, |store| {
        if let Some(existing) = store
            .runs
            .iter_mut()
            .find(|existing| existing.run_id == run.run_id)
        {
            existing.dispatch_status = RunDispatchStatus::Claimed;
            existing.outcome = None;
            existing.error = None;
            existing.attempts = existing.attempts.saturating_add(1);
            if existing.model_selection.is_none() {
                existing.model_selection = run.model_selection.clone();
            }
            existing.updated_at = now_ms();
        } else {
            store.runs.push(run.clone());
        }
        Ok(())
    })
}

pub fn mark_run_dispatch(
    root: &Path,
    run_id: &str,
    status: RunDispatchStatus,
    session_id: Option<&str>,
    error: Option<&str>,
) -> Result<()> {
    with_store(root, |store| {
        if let Some(run) = store.runs.iter_mut().find(|run| run.run_id == run_id) {
            run.dispatch_status = status;
            if session_id.is_some() {
                run.session_id = session_id.map(ToOwned::to_owned);
            }
            run.error = error.map(ToOwned::to_owned);
            run.updated_at = now_ms();
        }
        Ok(())
    })
}

/// Scheduled dispatch succeeded. Increment both display and scheduled counts,
/// advance the plan, and complete finite plans after their last allowed run.
pub fn mark_dispatched(
    root: &Path,
    automation_id: &str,
    dispatched_at: i64,
    next_run_at: Option<i64>,
) -> Result<()> {
    with_store(root, |store| {
        let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == automation_id)
        else {
            return Ok(());
        };
        automation.run_count = automation.run_count.saturating_add(1);
        automation.scheduled_run_count = automation.scheduled_run_count.saturating_add(1);
        automation.last_run_at = Some(dispatched_at);
        automation.dispatch_status = DispatchStatus::Dispatched;
        automation.dispatch_attempts = 0;
        automation.retry_at = None;
        automation.last_error = None;
        automation.running = false;
        automation.claimed_at = None;
        let reached_max = !automation.recurring
            && automation.scheduled_run_count >= automation.max_runs.unwrap_or(1);
        let reached_end = automation
            .end_at
            .is_some_and(|end| next_run_at.unwrap_or(i64::MAX) > end);
        if reached_max || reached_end {
            automation.lifecycle_status = LifecycleStatus::Completed;
            automation.enabled = false;
            automation.next_run_at = None;
        } else {
            if automation.enabled {
                automation.lifecycle_status = LifecycleStatus::Active;
            }
            automation.next_run_at = next_run_at;
        }
        automation.updated_at = dispatched_at;
        Ok(())
    })
}

/// Manual dispatch succeeded. It increments the display count once but leaves
/// the cron plan, finite budget and lifecycle untouched. The single-flight
/// claim stays held until the agent turn reaches a terminal outcome.
pub fn mark_manual_run_dispatched(
    root: &Path,
    run_id: &str,
    session_id: Option<&str>,
    dispatched_at: i64,
) -> Result<bool> {
    with_store(root, |store| {
        let Some(run) = store.runs.iter_mut().find(|run| run.run_id == run_id) else {
            return Ok(false);
        };
        if run.dispatch_status == RunDispatchStatus::Dispatched {
            return Ok(false);
        }
        let automation_id = run.automation_id.clone();
        run.dispatch_status = RunDispatchStatus::Dispatched;
        if session_id.is_some() {
            run.session_id = session_id.map(ToOwned::to_owned);
        }
        run.error = None;
        run.updated_at = dispatched_at;
        if let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == automation_id)
        {
            automation.run_count = automation.run_count.saturating_add(1);
            automation.last_run_at = Some(dispatched_at);
            automation.updated_at = dispatched_at;
        }
        Ok(true)
    })
}

pub fn mark_run_outcome(
    root: &Path,
    run_id: &str,
    outcome: RunOutcome,
    error: Option<&str>,
) -> Result<()> {
    with_store(root, |store| {
        let now = now_ms();
        let Some(run) = store.runs.iter_mut().find(|run| run.run_id == run_id) else {
            return Ok(());
        };
        if outcome == RunOutcome::Running
            && run
                .outcome
                .is_some_and(|current| current != RunOutcome::Running)
        {
            return Ok(());
        }
        run.outcome = Some(outcome);
        if error.is_some() {
            run.error = error.map(ToOwned::to_owned);
        }
        run.updated_at = now;
        if outcome != RunOutcome::Running && run.trigger == Trigger::Manual {
            let automation_id = run.automation_id.clone();
            if let Some(automation) = store
                .automations
                .iter_mut()
                .find(|automation| automation.automation_id == automation_id)
            {
                automation.running = false;
                automation.claimed_at = None;
                automation.updated_at = now;
            }
        }
        Ok(())
    })
}

/// Record a missed window and advance without running. A pure one-shot task
/// becomes completed: its scheduled moment is not an interval promise.
pub fn skip_and_reschedule(
    root: &Path,
    automation_id: &str,
    run_id: &str,
    scheduled_at: i64,
    reason: &str,
    next_run_at: Option<i64>,
    finalize: bool,
) -> Result<()> {
    with_store(root, |store| {
        let now = now_ms();
        if let Some(run) = store.runs.iter_mut().find(|run| run.run_id == run_id) {
            run.dispatch_status = RunDispatchStatus::Skipped;
            run.error = Some(reason.to_string());
            run.updated_at = now;
        } else {
            store.runs.push(AutomationRun {
                run_id: run_id.to_string(),
                automation_id: automation_id.to_string(),
                scheduled_at: Some(scheduled_at),
                trigger: Trigger::Schedule,
                dispatch_status: RunDispatchStatus::Skipped,
                error: Some(reason.to_string()),
                attempts: 0,
                created_at: now,
                updated_at: now,
                ..AutomationRun::default()
            });
        }
        if let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == automation_id)
        {
            if finalize {
                automation.lifecycle_status = LifecycleStatus::Completed;
                automation.enabled = false;
                automation.next_run_at = None;
            } else {
                automation.next_run_at = next_run_at;
            }
            automation.running = false;
            automation.claimed_at = None;
            automation.dispatch_status = DispatchStatus::Idle;
            automation.dispatch_attempts = 0;
            automation.retry_at = None;
            automation.updated_at = now;
        }
        Ok(())
    })
}

pub fn mark_dispatch_failed(
    root: &Path,
    automation_id: &str,
    failed_at: i64,
    error: &str,
    permanent: bool,
    next_run_at: Option<i64>,
) -> Result<()> {
    with_store(root, |store| {
        let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == automation_id)
        else {
            return Ok(());
        };
        if permanent {
            automation.dispatch_status = DispatchStatus::FailedToDispatch;
            automation.lifecycle_status = LifecycleStatus::Failed;
            automation.enabled = false;
            automation.running = false;
            automation.claimed_at = None;
            automation.last_error = Some(error.to_string());
            automation.updated_at = failed_at;
            return Ok(());
        }
        let attempts = automation.dispatch_attempts.saturating_add(1);
        if attempts >= DISPATCH_MAX_ATTEMPTS {
            if automation.recurring {
                automation.dispatch_status = DispatchStatus::Idle;
                automation.dispatch_attempts = 0;
                automation.retry_at = None;
                automation.running = false;
                automation.claimed_at = None;
                automation.next_run_at = next_run_at;
                automation.last_error = Some(error.to_string());
            } else {
                automation.dispatch_status = DispatchStatus::FailedToDispatch;
                automation.lifecycle_status = LifecycleStatus::Failed;
                automation.enabled = false;
                automation.running = false;
                automation.claimed_at = None;
                automation.last_error = Some(error.to_string());
            }
            automation.updated_at = failed_at;
            return Ok(());
        }
        automation.dispatch_status = DispatchStatus::FailedToDispatch;
        automation.dispatch_attempts = attempts;
        automation.retry_at = Some(compute_retry_at(failed_at, attempts));
        automation.running = false;
        automation.claimed_at = None;
        automation.last_error = Some(error.to_string());
        automation.updated_at = failed_at;
        Ok(())
    })
}

pub fn compute_retry_at(now: i64, attempts: u32) -> i64 {
    let exponent = attempts.saturating_sub(1).min(16);
    let backoff = DISPATCH_RETRY_BASE_MS
        .saturating_mul(1i64 << exponent)
        .min(DISPATCH_RETRY_CAP_MS);
    now.saturating_add(backoff)
}

/// Release a manual run that could not be handed to the Agent panel yet, so the
/// scheduler can retry it immediately on the next tick.
pub fn release_manual_run_claim(root: &Path, automation_id: &str, run_id: &str) -> Result<()> {
    with_store(root, |store| {
        let now = now_ms();
        if let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == automation_id)
        {
            automation.running = false;
            automation.claimed_at = None;
            automation.updated_at = now;
        }
        if let Some(run) = store.runs.iter_mut().find(|run| run.run_id == run_id)
            && run.dispatch_status == RunDispatchStatus::Claimed
        {
            run.attempts = 0;
            run.updated_at = now;
        }
        Ok(())
    })
}

pub fn release_claim(root: &Path, automation_id: &str) -> Result<()> {
    with_store(root, |store| {
        if let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == automation_id)
            && automation.running
        {
            automation.running = false;
            automation.claimed_at = None;
            automation.dispatch_status = DispatchStatus::Idle;
            automation.updated_at = now_ms();
        }
        Ok(())
    })
}

/// Keep a long manual run from being mistaken for a crashed claim.
pub fn touch_manual_claim(root: &Path, automation_id: &str) -> Result<()> {
    with_store(root, |store| {
        let now = now_ms();
        if let Some(automation) = store
            .automations
            .iter_mut()
            .find(|automation| automation.automation_id == automation_id)
            && automation.running
        {
            automation.claimed_at = Some(now);
            automation.updated_at = now;
        }
        Ok(())
    })
}

/// Complete the exact planned moment of a task, used by the manager preview.
pub fn next_run_for(automation: &Automation, from: i64) -> Option<i64> {
    compute_automation_next_run_at(automation, from)
}

pub fn format_timestamp(timestamp: Option<i64>) -> String {
    let Some(timestamp) = timestamp else {
        return "-".to_string();
    };
    chrono::Local
        .timestamp_millis_opt(timestamp)
        .single()
        .map(|date| date.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "-".to_string())
}

fn weekday_name(day: u32) -> &'static str {
    match day % 7 {
        1 => "周一",
        2 => "周二",
        3 => "周三",
        4 => "周四",
        5 => "周五",
        6 => "周六",
        _ => "周日",
    }
}

fn schedule_rule_text(rule: &ScheduleRule) -> String {
    let time = format!("{:02}:{:02}", rule.hour, rule.minute);
    let interval = rule.interval.max(1);
    match rule.unit {
        ScheduleUnit::Minute => format!("每 {interval} 分钟"),
        ScheduleUnit::Hourly => format!("每 {interval} 小时第 {:02} 分", rule.minute),
        ScheduleUnit::Daily => {
            if interval == 1 {
                format!("每天 {time}")
            } else {
                format!("每 {interval} 天 {time}")
            }
        }
        ScheduleUnit::Weekly => {
            let mut days = rule
                .weekdays
                .clone()
                .filter(|days| !days.is_empty())
                .unwrap_or_else(|| vec![1]);
            days.sort_unstable();
            days.dedup();
            let days = days
                .iter()
                .map(|day| weekday_name(*day))
                .collect::<Vec<_>>()
                .join("、");
            if interval == 1 {
                format!("每周 {days} {time}")
            } else {
                format!("每 {interval} 周 {days} {time}")
            }
        }
        ScheduleUnit::Monthly => {
            if rule.monthly_mode == Some(MonthlyMode::Weekday) {
                let weekday = rule
                    .weekdays
                    .as_deref()
                    .and_then(|days| days.first())
                    .copied()
                    .unwrap_or(1);
                format!("每 {interval} 个月首个{} {time}", weekday_name(weekday))
            } else {
                let mut days = rule
                    .month_days
                    .clone()
                    .filter(|days| !days.is_empty())
                    .unwrap_or_else(|| vec![1]);
                days.sort_unstable();
                let days = days
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("每 {interval} 个月 {days} 日 {time}")
            }
        }
        ScheduleUnit::Yearly => {
            let month = rule
                .months
                .as_deref()
                .and_then(|months| months.first())
                .copied()
                .unwrap_or(1);
            let day = rule
                .month_days
                .as_deref()
                .and_then(|days| days.first())
                .copied()
                .unwrap_or(1);
            format!("每 {interval} 年 {month} 月 {day} 日 {time}")
        }
    }
}

fn cron_number(token: &str) -> Option<u32> {
    token.parse::<u32>().ok()
}

/// Human-readable schedule summary used by the management page. Unknown cron
/// shapes intentionally render as "自定义" rather than a misleading guess.
pub fn describe_schedule(automation: &Automation) -> String {
    if automation.is_one_shot() {
        return "自定义（单次）".to_string();
    }
    if let Some(rule) = &automation.schedule_rule {
        return schedule_rule_text(rule);
    }
    let parts = automation.cron_expr.split_whitespace().collect::<Vec<_>>();
    if parts.len() == 5 {
        if let Some(step) = parts[0].strip_prefix("*/").and_then(cron_number)
            && parts[1..].iter().all(|part| *part == "*")
        {
            return format!("每 {step} 分钟");
        }
        let minute = cron_number(parts[0]);
        let hour = cron_number(parts[1]);
        let dom = cron_number(parts[2]);
        let month = cron_number(parts[3]);
        let dow = parts[4];
        if let (Some(minute), Some(hour)) = (minute, hour) {
            let time = format!("{hour:02}:{minute:02}");
            if parts[2] == "*" && parts[3] == "*" && dow == "*" {
                return format!("每天 {time}");
            }
            if parts[2] == "*" && parts[3] == "*" && dow == "1-5" {
                return format!("每个工作日 {time}");
            }
            if parts[2] == "*" && parts[3] == "*" && dow != "*" {
                let mut days = dow.split(',').filter_map(cron_number).collect::<Vec<_>>();
                if !days.is_empty() {
                    days.sort_unstable();
                    let days = days
                        .iter()
                        .map(|day| weekday_name(*day))
                        .collect::<Vec<_>>()
                        .join("、");
                    return format!("每周 {days} {time}");
                }
            }
            if parts[3] == "*" && dow == "*" {
                if let Some(day) = dom {
                    return format!("每月 {day} 日 {time}");
                }
            }
            if dow == "*" {
                if let (Some(day), Some(month)) = (dom, month) {
                    return format!("{month} 月 {day} 日 {time}");
                }
            }
        }
    }
    "自定义".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn create_minute(root: &Path, title: &str, every: u32) -> Automation {
        try_create_minute(root, title, every).unwrap()
    }

    fn try_create_minute(root: &Path, title: &str, every: u32) -> Result<Automation> {
        create(
            root,
            CreateAutomation {
                title: title.into(),
                cron: Some(format!("*/{every} * * * *")),
                prompt: "check the library".into(),
                ..CreateAutomation::default()
            },
        )
    }

    #[test]
    fn creates_cron_tasks_and_lists_them_newest_first() {
        let dir = root();
        let first = create_minute(dir.path(), "first", 20);
        let second = create_minute(dir.path(), "second", 30);
        assert!(first.schedule_rule.is_some());
        assert_eq!(first.schedule_rule.as_ref().unwrap().interval, 20);
        let list = list(dir.path()).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].automation_id, second.automation_id);
    }

    #[test]
    fn update_with_an_interval_carrier_persists_the_anchored_rule() {
        let dir = root();
        let automation = create_minute(dir.path(), "carrier", 20);
        let before = now_ms();
        let updated = update(
            dir.path(),
            &automation.automation_id,
            UpdateAutomation {
                cron: Some("*/30 * * * *".into()),
                interval_unit: Some(ScheduleUnit::Minute),
                interval: Some(30),
                ..UpdateAutomation::default()
            },
        )
        .unwrap()
        .unwrap();
        let rule = updated.schedule_rule.expect("carrier rule");
        assert_eq!(rule.unit, ScheduleUnit::Minute);
        assert_eq!(rule.interval, 30);
        assert!(rule.anchor_at >= before);
        assert_eq!(updated.cron_expr, "*/30 * * * *");
        assert!(updated.next_run_at.unwrap() >= before + 25 * 60_000);
    }

    #[test]
    fn switching_from_interval_to_a_plain_cron_recomputes_the_next_run() {
        let dir = root();
        let automation = create_minute(dir.path(), "switch", 20);
        let before = now_ms();
        let updated = update(
            dir.path(),
            &automation.automation_id,
            UpdateAutomation {
                cron: Some("0 9 * * *".into()),
                schedule_rule: Some(None),
                ..UpdateAutomation::default()
            },
        )
        .unwrap()
        .unwrap();
        assert!(updated.schedule_rule.is_none());
        assert_eq!(
            updated.next_run_at,
            crate::agent::automation_cron::compute_next_run_at("0 9 * * *", before)
        );
    }

    #[test]
    fn update_rejects_zero_max_runs() {
        let dir = root();
        let automation = create_minute(dir.path(), "zero", 20);
        let error = update(
            dir.path(),
            &automation.automation_id,
            UpdateAutomation {
                recurring: Some(false),
                max_runs: Some(Some(0)),
                ..UpdateAutomation::default()
            },
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("maxRuns"), "{error:#}");
    }

    #[test]
    fn schedule_rule_writes_camel_case_and_reads_legacy_snake_case() {
        let rule = ScheduleRule {
            unit: ScheduleUnit::Monthly,
            interval: 1,
            hour: 9,
            minute: 0,
            anchor_at: 42,
            month_days: Some(vec![1, 15]),
            monthly_mode: Some(MonthlyMode::Date),
            ..ScheduleRule::default()
        };
        let json = serde_json::to_string(&rule).unwrap();
        assert!(json.contains("\"anchorAt\":42"), "{json}");
        assert!(json.contains("\"monthDays\":[1,15]"), "{json}");
        let legacy: ScheduleRule = serde_json::from_str(
            r#"{"unit":"monthly","interval":1,"hour":9,"minute":0,"anchor_at":42,"month_days":[1,15],"monthly_mode":"date"}"#,
        )
        .unwrap();
        assert_eq!(legacy, rule);
    }

    #[test]
    fn enforces_the_twenty_task_limit() {
        let dir = root();
        for index in 0..AUTOMATION_CREATE_LIMIT {
            try_create_minute(dir.path(), &format!("task {index}"), 20).unwrap();
        }
        let error = try_create_minute(dir.path(), "overflow", 20).unwrap_err();
        assert!(
            format!("{error:#}").contains(AUTOMATION_CREATE_LIMIT_ERROR_CODE),
            "{error:#}"
        );
    }

    #[test]
    fn relative_delay_creates_a_one_shot_anchored_to_the_host_clock() {
        let dir = root();
        let before = now_ms();
        let automation = create(
            dir.path(),
            CreateAutomation {
                title: "reminder".into(),
                prompt: "remind me".into(),
                delay_minutes: Some(8),
                ..CreateAutomation::default()
            },
        )
        .unwrap();
        assert!(!automation.recurring);
        assert!(automation.is_one_shot());
        let next = automation.next_run_at.unwrap();
        assert!((next - (before + 8 * 60_000)).abs() < 2_000);
        assert!(automation.cron_expr.ends_with(" *"));
    }

    #[test]
    fn manual_runs_do_not_change_the_cron_plan_or_consume_finite_runs() {
        let dir = root();
        let automation = create_minute(dir.path(), "manual", 20);
        let planned = automation.next_run_at;
        let (_, run) = run_now(dir.path(), &automation.automation_id)
            .unwrap()
            .unwrap();
        assert_eq!(run.trigger, Trigger::Manual);
        let claimed = claim_manual_run(dir.path(), now_ms()).unwrap().unwrap();
        assert_eq!(claimed.1.run_id, run.run_id);
        mark_manual_run_dispatched(dir.path(), &run.run_id, Some("chat-1"), now_ms()).unwrap();
        mark_run_outcome(dir.path(), &run.run_id, RunOutcome::Succeeded, None).unwrap();
        let loaded = get(dir.path(), &automation.automation_id).unwrap().unwrap();
        assert_eq!(loaded.next_run_at, planned);
        assert_eq!(loaded.scheduled_run_count, 0);
        assert_eq!(loaded.run_count, 1);
        assert!(!loaded.running);
    }

    #[test]
    fn finite_tasks_complete_after_the_scheduled_limit() {
        let dir = root();
        let automation = create(
            dir.path(),
            CreateAutomation {
                title: "twice".into(),
                cron: Some("*/20 * * * *".into()),
                prompt: "check".into(),
                recurring: Some(false),
                max_runs: Some(2),
                ..CreateAutomation::default()
            },
        )
        .unwrap();
        let now = automation.next_run_at.unwrap();
        let claimed = claim_due(dir.path(), now, 1).unwrap();
        assert_eq!(claimed.len(), 1);
        mark_dispatched(
            dir.path(),
            &automation.automation_id,
            now,
            Some(now + 60_000),
        )
        .unwrap();
        let loaded = get(dir.path(), &automation.automation_id).unwrap().unwrap();
        assert_eq!(loaded.scheduled_run_count, 1);
        assert_eq!(loaded.lifecycle_status, LifecycleStatus::Active);
        let second = claim_due(dir.path(), now + 60_000, 1).unwrap();
        assert_eq!(second.len(), 1);
        mark_dispatched(dir.path(), &automation.automation_id, now + 60_000, None).unwrap();
        let loaded = get(dir.path(), &automation.automation_id).unwrap().unwrap();
        assert_eq!(loaded.lifecycle_status, LifecycleStatus::Completed);
        assert!(loaded.next_run_at.is_none());
        assert!(!loaded.enabled);
    }

    #[test]
    fn missed_windows_are_skipped_without_incrementing_the_run_count() {
        let dir = root();
        let automation = create_minute(dir.path(), "missed", 20);
        let due = automation.next_run_at.unwrap();
        let claimed = claim_due(dir.path(), due + 10 * 60_000, 1).unwrap();
        assert_eq!(claimed.len(), 1);
        let scheduled_at = resolve_scheduled_at(&claimed[0], due + 10 * 60_000);
        let run_id = schedule_run_id(&automation.automation_id, scheduled_at);
        skip_and_reschedule(
            dir.path(),
            &automation.automation_id,
            &run_id,
            scheduled_at,
            "computer_asleep_or_app_not_running",
            Some(due + 20 * 60_000),
            false,
        )
        .unwrap();
        let loaded = get(dir.path(), &automation.automation_id).unwrap().unwrap();
        assert_eq!(loaded.run_count, 0);
        assert!(!loaded.running);
        let runs = list_runs(dir.path(), &automation.automation_id).unwrap();
        assert_eq!(runs[0].dispatch_status, RunDispatchStatus::Skipped);
    }

    #[test]
    fn paused_tasks_survive_a_list_round_trip() {
        let dir = root();
        let automation = create_minute(dir.path(), "paused", 20);
        set_enabled(dir.path(), &automation.automation_id, false).unwrap();
        let loaded = get(dir.path(), &automation.automation_id).unwrap().unwrap();
        assert_eq!(loaded.lifecycle_status, LifecycleStatus::Paused);
        assert!(!loaded.enabled);
        assert!(loaded.next_run_at.is_some());
    }

    #[test]
    fn retry_backoff_stops_at_the_cap() {
        assert_eq!(compute_retry_at(0, 1), 30_000);
        assert_eq!(compute_retry_at(0, 2), 60_000);
        assert_eq!(compute_retry_at(0, 20), DISPATCH_RETRY_CAP_MS);
    }
}
