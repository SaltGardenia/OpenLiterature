//! Automation management page opened from the Agent menu.
//!
//! The page mirrors ZCode's scheduled-tasks centre: a status-filtered list,
//! create/edit forms with cron builder or custom repeat, model/permission
//! selection, enable/pause, run now, delete and per-task run history.

use std::path::PathBuf;
use std::time::Duration;

use chrono::{Local, NaiveDate, TimeZone};
use gpui::{
    AnyElement, Context, Div, ElementId, Entity, Render, SharedString, Task, Window, div,
    prelude::*, px, rgb,
};
use gpui_component::input::{Textarea, TextareaState};
use serde_json::Value;

use crate::agent::{
    automation::{
        self, Automation, AutomationRun, CreateAutomation, ModelSelection, MonthlyMode,
        RunDispatchStatus, RunOutcome, ScheduleRule, ScheduleUnit, Trigger, UpdateAutomation,
    },
    config as agent_config,
    permissions::PermissionMode,
};
use crate::i18n::tr;
use crate::theme;
use crate::ui::{self, text_input::TextInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewMode {
    List,
    Create,
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorTab {
    Settings,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusFilter {
    All,
    InProgress,
    Completed,
    Failed,
}

impl StatusFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => tr!("全部", "All"),
            Self::InProgress => tr!("进行中", "In progress"),
            Self::Completed => tr!("已完成", "Completed"),
            Self::Failed => tr!("失败", "Failed"),
        }
    }

    fn matches(self, automation: &Automation) -> bool {
        match self {
            Self::All => true,
            Self::InProgress => {
                !automation.has_failure_state()
                    && automation.status_kind() != automation::LifecycleStatus::Completed
            }
            Self::Completed => {
                !automation.has_failure_state()
                    && automation.status_kind() == automation::LifecycleStatus::Completed
            }
            Self::Failed => automation.has_failure_state(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frequency {
    Hourly,
    Daily,
    Weekdays,
    Weekly,
    Monthly,
    Custom,
}

impl Frequency {
    fn label(self) -> &'static str {
        match self {
            Self::Hourly => tr!("每小时", "Hourly"),
            Self::Daily => tr!("每天", "Daily"),
            Self::Weekdays => tr!("工作日", "Weekdays"),
            Self::Weekly => tr!("每周", "Weekly"),
            Self::Monthly => tr!("每月", "Monthly"),
            Self::Custom => tr!("自定义", "Custom"),
        }
    }
}

pub struct AutomationPage {
    root: PathBuf,
    automations: Vec<Automation>,
    runs: Vec<AutomationRun>,
    mode: ViewMode,
    editor_tab: EditorTab,
    editing_id: Option<String>,
    filter: StatusFilter,
    title_input: Entity<TextInput>,
    prompt_input: Entity<TextareaState>,
    time_input: Entity<TextInput>,
    interval_input: Entity<TextInput>,
    day_input: Entity<TextInput>,
    month_input: Entity<TextInput>,
    max_runs_input: Entity<TextInput>,
    end_input: Entity<TextInput>,
    frequency: Frequency,
    weekdays: Vec<u32>,
    custom_unit: ScheduleUnit,
    custom_monthly_mode: MonthlyMode,
    recurring: bool,
    ends: bool,
    model: Option<ModelSelection>,
    model_menu_open: bool,
    permission: PermissionMode,
    permission_menu_open: bool,
    schedule_locked: bool,
    error: Option<String>,
    notice: Option<String>,
    pending_delete: Option<String>,
    agent: agent_config::AgentConfig,
    _poll_task: Task<()>,
}

impl AutomationPage {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title_input = cx.new(|cx| {
            TextInput::new(
                tr!(
                    "例如：每 20 分钟检查新论文",
                    "e.g. Check new papers every 20 minutes"
                ),
                cx,
            )
        });
        let prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 9)
                .placeholder(tr!(
                    "写清每次触发时要完成的完整工作；不要在任务里再创建任务。",
                    "Describe the complete work each fire should finish; do not create another automation."
                ))
        });
        let time_input = cx.new(|cx| TextInput::with_content("09:00", "09:00", cx));
        let interval_input = cx.new(|cx| TextInput::with_content("1", "1", cx));
        let day_input = cx.new(|cx| TextInput::with_content("1", "1", cx));
        let month_input = cx.new(|cx| TextInput::with_content("1", "1", cx));
        let max_runs_input = cx.new(|cx| TextInput::with_content("1", "1", cx));
        let end_input = cx.new(|cx| TextInput::new("YYYY-MM-DD", cx));
        let agent = agent_config::load_agent();
        let mut page = Self {
            root,
            automations: Vec::new(),
            runs: Vec::new(),
            mode: ViewMode::List,
            editor_tab: EditorTab::Settings,
            editing_id: None,
            filter: StatusFilter::All,
            title_input,
            prompt_input,
            time_input,
            interval_input,
            day_input,
            month_input,
            max_runs_input,
            end_input,
            frequency: Frequency::Daily,
            weekdays: vec![1],
            custom_unit: ScheduleUnit::Daily,
            custom_monthly_mode: MonthlyMode::Date,
            recurring: true,
            ends: false,
            model: None,
            model_menu_open: false,
            permission: PermissionMode::default(),
            permission_menu_open: false,
            schedule_locked: false,
            error: None,
            notice: None,
            pending_delete: None,
            agent,
            _poll_task: Task::ready(()),
        };
        page.reload(cx);
        page._poll_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = this.update(cx, |this, cx| this.reload(cx));
            }
        });
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        match automation::list(&self.root) {
            Ok(automations) => {
                self.automations = automations;
                self.error = None;
            }
            Err(error) => {
                self.automations.clear();
                self.error = Some(format!("{error:#}"));
            }
        }
        if self.mode == ViewMode::Edit
            && let Some(id) = self.editing_id.as_deref()
        {
            if !self.automations.iter().any(|item| item.automation_id == id) {
                self.mode = ViewMode::List;
                self.editing_id = None;
                self.runs.clear();
            } else {
                match automation::list_runs(&self.root, id) {
                    Ok(runs) => self.runs = runs,
                    Err(error) => self.error = Some(format!("{error:#}")),
                }
            }
        }
        if let Some(pending) = self.pending_delete.as_deref()
            && !self
                .automations
                .iter()
                .any(|automation| automation.automation_id == pending)
        {
            self.pending_delete = None;
        }
        cx.notify();
    }

    fn active_route(&self) -> Option<ModelSelection> {
        self.agent
            .active_route()
            .map(|(provider, model)| ModelSelection {
                provider_id: provider.id.clone(),
                model_id: model,
            })
    }

    fn reset_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent = agent_config::load_agent();
        self.mode = ViewMode::Create;
        self.editor_tab = EditorTab::Settings;
        self.editing_id = None;
        self.frequency = Frequency::Daily;
        self.weekdays = vec![1];
        self.custom_unit = ScheduleUnit::Daily;
        self.custom_monthly_mode = MonthlyMode::Date;
        self.recurring = true;
        self.ends = false;
        self.model = self.active_route();
        self.permission = PermissionMode::default();
        self.model_menu_open = false;
        self.permission_menu_open = false;
        self.schedule_locked = false;
        self.error = None;
        self.notice = None;
        self.pending_delete = None;
        self.title_input
            .update(cx, |input, cx| input.replace_content("", cx));
        self.prompt_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.time_input
            .update(cx, |input, cx| input.replace_content("09:00", cx));
        self.interval_input
            .update(cx, |input, cx| input.replace_content("1", cx));
        self.day_input
            .update(cx, |input, cx| input.replace_content("1", cx));
        self.month_input
            .update(cx, |input, cx| input.replace_content("1", cx));
        self.max_runs_input
            .update(cx, |input, cx| input.replace_content("1", cx));
        self.end_input
            .update(cx, |input, cx| input.replace_content("", cx));
        self.runs.clear();
        cx.notify();
    }

    fn open_edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(automation) = self
            .automations
            .iter()
            .find(|automation| automation.automation_id == id)
            .cloned()
        else {
            return;
        };
        self.agent = agent_config::load_agent();
        self.mode = ViewMode::Edit;
        self.editor_tab = EditorTab::Settings;
        self.editing_id = Some(automation.automation_id.clone());
        self.title_input.update(cx, |input, cx| {
            input.replace_content(automation.title.clone(), cx)
        });
        self.prompt_input.update(cx, |input, cx| {
            input.set_value(automation.prompt.clone(), window, cx)
        });
        self.recurring = automation.recurring;
        self.ends = automation.end_at.is_some();
        self.end_input.update(cx, |input, cx| {
            input.replace_content(
                automation
                    .end_at
                    .and_then(|at| {
                        Local
                            .timestamp_millis_opt(at)
                            .single()
                            .map(|date| date.format("%Y-%m-%d").to_string())
                    })
                    .unwrap_or_default(),
                cx,
            )
        });
        self.max_runs_input.update(cx, |input, cx| {
            input.replace_content(automation.max_runs.unwrap_or(1).to_string(), cx)
        });
        self.model = automation
            .model_selection
            .clone()
            .or_else(|| self.active_route());
        self.permission = automation.mode.unwrap_or_default();
        self.schedule_locked = automation.target_conversation().is_some();
        self.model_menu_open = false;
        self.permission_menu_open = false;
        self.error = None;
        self.notice = None;
        self.pending_delete = None;
        let (hour, minute) = automation
            .schedule_rule
            .as_ref()
            .map(|rule| (rule.hour, rule.minute))
            .or_else(|| parse_time_from_cron(&automation.cron_expr))
            .unwrap_or((9, 0));
        self.time_input.update(cx, |input, cx| {
            input.replace_content(format!("{hour:02}:{minute:02}"), cx)
        });
        self.frequency = Frequency::Daily;
        self.weekdays = vec![1];
        self.custom_unit = ScheduleUnit::Daily;
        self.custom_monthly_mode = MonthlyMode::Date;
        self.day_input
            .update(cx, |input, cx| input.replace_content("1", cx));
        self.month_input
            .update(cx, |input, cx| input.replace_content("1", cx));
        self.interval_input
            .update(cx, |input, cx| input.replace_content("1", cx));
        if let Some(rule) = &automation.schedule_rule {
            self.frequency = Frequency::Custom;
            self.custom_unit = rule.unit;
            self.custom_monthly_mode = rule.monthly_mode.unwrap_or(MonthlyMode::Date);
            self.interval_input.update(cx, |input, cx| {
                input.replace_content(rule.interval.to_string(), cx)
            });
            if let Some(days) = &rule.weekdays
                && !days.is_empty()
            {
                self.weekdays = days.clone();
            }
            if let Some(days) = &rule.month_days {
                self.day_input.update(cx, |input, cx| {
                    input.replace_content(
                        days.iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join(","),
                        cx,
                    )
                });
            }
            if let Some(months) = &rule.months
                && let Some(month) = months.first()
            {
                self.month_input
                    .update(cx, |input, cx| input.replace_content(month.to_string(), cx));
            }
        } else if let Some(parsed) = parse_cron_for_editor(&automation.cron_expr) {
            self.frequency = parsed.frequency;
            self.weekdays = parsed.weekdays;
            self.custom_unit = parsed.custom_unit;
            self.interval_input.update(cx, |input, cx| {
                input.replace_content(parsed.interval.to_string(), cx)
            });
            self.day_input.update(cx, |input, cx| {
                input.replace_content(parsed.day.to_string(), cx)
            });
        }
        if let Ok(runs) = automation::list_runs(&self.root, id) {
            self.runs = runs;
        }
        cx.notify();
    }

    fn selected_model_label(&self) -> String {
        let Some(selection) = &self.model else {
            return tr!("未选择模型", "No model").to_string();
        };
        let provider = self
            .agent
            .provider(&selection.provider_id)
            .map(|provider| provider.name.clone())
            .unwrap_or_else(|| selection.provider_id.clone());
        format!("{provider} · {}", selection.model_id)
    }

    fn model_options(&self) -> Vec<(ModelSelection, String)> {
        let mut options = Vec::new();
        for provider in self
            .agent
            .providers
            .iter()
            .filter(|provider| provider.enabled)
        {
            for model in provider.enabled_models() {
                options.push((
                    ModelSelection {
                        provider_id: provider.id.clone(),
                        model_id: model.clone(),
                    },
                    format!("{} · {model}", provider.name),
                ));
            }
        }
        options
    }

    fn status_text(&self, automation: &Automation) -> (&'static str, u32) {
        if automation.has_failure_state() {
            return (tr!("失败", "Failed"), theme::colors().red);
        }
        match automation.status_kind() {
            automation::LifecycleStatus::Active => {
                if automation.running {
                    (tr!("运行中", "Running"), theme::colors().accent)
                } else {
                    (tr!("已启用", "Active"), theme::colors().green)
                }
            }
            automation::LifecycleStatus::Paused => (tr!("已暂停", "Paused"), theme::colors().muted),
            automation::LifecycleStatus::Completed => {
                (tr!("已完成", "Completed"), theme::colors().muted)
            }
            automation::LifecycleStatus::Failed => (tr!("失败", "Failed"), theme::colors().red),
        }
    }

    fn parse_time(&self, cx: &Context<Self>) -> Result<(u32, u32), String> {
        parse_time_value(self.time_input.read(cx).content())
            .ok_or_else(|| tr!("时间格式应为 HH:MM", "Time must use HH:MM").to_string())
    }

    fn parse_days(&self, cx: &Context<Self>) -> Result<Vec<u32>, String> {
        let text = self.day_input.read(cx).content();
        let mut days = Vec::new();
        for piece in text.split(',') {
            let day = piece
                .trim()
                .parse::<u32>()
                .map_err(|_| tr!("日期必须是 1-31", "Day must be 1-31").to_string())?;
            if !(1..=31).contains(&day) {
                return Err(tr!("日期必须是 1-31", "Day must be 1-31").to_string());
            }
            if !days.contains(&day) {
                days.push(day);
            }
        }
        if days.is_empty() {
            return Err(tr!("日期不能为空", "Day cannot be empty").to_string());
        }
        days.sort_unstable();
        Ok(days)
    }

    fn build_schedule(&self, cx: &Context<Self>) -> Result<(String, Option<ScheduleRule>), String> {
        let (hour, minute) = self.parse_time(cx)?;
        if hour > 23 || minute > 59 {
            return Err(tr!("时间超出范围", "Time is out of range").to_string());
        }
        let interval = self
            .interval_input
            .read(cx)
            .content()
            .trim()
            .parse::<u32>()
            .unwrap_or(1)
            .clamp(1, 200);
        let day = self
            .day_input
            .read(cx)
            .content()
            .trim()
            .parse::<u32>()
            .unwrap_or(1)
            .clamp(1, 31);
        let month = self
            .month_input
            .read(cx)
            .content()
            .trim()
            .parse::<u32>()
            .unwrap_or(1)
            .clamp(1, 12);
        let days = self.parse_days(cx)?;
        let mut weekdays = self.weekdays.clone();
        if weekdays.is_empty() {
            weekdays.push(1);
        }
        weekdays.sort_unstable();
        weekdays.dedup();
        let cron = match self.frequency {
            Frequency::Hourly => format!("{minute} * * * *"),
            Frequency::Daily => format!("{minute} {hour} * * *"),
            Frequency::Weekdays => format!("{minute} {hour} * * 1-5"),
            Frequency::Weekly => format!(
                "{minute} {hour} * * {}",
                weekdays
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Frequency::Monthly => format!("{minute} {hour} {day} * *"),
            Frequency::Custom => match self.custom_unit {
                ScheduleUnit::Minute => {
                    if interval <= 59 {
                        format!("*/{interval} * * * *")
                    } else {
                        "* * * * *".to_string()
                    }
                }
                ScheduleUnit::Hourly => {
                    if interval <= 24 {
                        format!("{minute} */{interval} * * *")
                    } else {
                        format!("{minute} * * * *")
                    }
                }
                ScheduleUnit::Daily => {
                    if interval <= 31 {
                        format!("{minute} {hour} */{interval} * *")
                    } else {
                        format!("{minute} {hour} * * *")
                    }
                }
                ScheduleUnit::Weekly => format!(
                    "{minute} {hour} * * {}",
                    weekdays
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                ),
                ScheduleUnit::Monthly => {
                    if self.custom_monthly_mode == MonthlyMode::Weekday {
                        format!("{minute} {hour} * * {}#1", weekdays[0])
                    } else {
                        format!(
                            "{minute} {hour} {} * *",
                            days.iter()
                                .map(u32::to_string)
                                .collect::<Vec<_>>()
                                .join(",")
                        )
                    }
                }
                ScheduleUnit::Yearly => format!("{minute} {hour} {day} {month} *"),
            },
        };
        if !crate::agent::automation_cron::is_valid_cron_expr(&cron) {
            return Err(tr!(
                "生成的 cron 表达式不合法，请检查时间与日期",
                "The generated cron expression is invalid; check the time and date"
            )
            .to_string());
        }
        if self.frequency != Frequency::Custom {
            return Ok((cron, None));
        }
        let rule = ScheduleRule {
            unit: self.custom_unit,
            interval,
            hour,
            minute,
            anchor_at: automation::now_ms(),
            weekdays: match self.custom_unit {
                ScheduleUnit::Weekly => Some(weekdays.clone()),
                ScheduleUnit::Monthly if self.custom_monthly_mode == MonthlyMode::Weekday => {
                    Some(vec![weekdays[0]])
                }
                _ => None,
            },
            month_days: match self.custom_unit {
                ScheduleUnit::Monthly if self.custom_monthly_mode == MonthlyMode::Date => {
                    Some(days.clone())
                }
                ScheduleUnit::Yearly => Some(vec![day]),
                _ => None,
            },
            months: (self.custom_unit == ScheduleUnit::Yearly).then_some(vec![month]),
            monthly_mode: (self.custom_unit == ScheduleUnit::Monthly)
                .then_some(self.custom_monthly_mode),
        };
        crate::agent::automation_cron::validate_schedule_rule(&rule)
            .map_err(|error| format!("{error:#}"))?;
        Ok((cron, Some(rule)))
    }

    fn end_timestamp(&self, cx: &Context<Self>) -> Result<Option<i64>, String> {
        if !self.ends {
            return Ok(None);
        }
        let text = self.end_input.read(cx).content().trim();
        let date = NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| {
            tr!("结束日期格式应为 YYYY-MM-DD", "End date must be YYYY-MM-DD").to_string()
        })?;
        Local
            .with_ymd_and_hms(
                chrono::Datelike::year(&date),
                chrono::Datelike::month(&date),
                chrono::Datelike::day(&date),
                23,
                59,
                59,
            )
            .earliest()
            .map(|date| Some(date.timestamp_millis()))
            .ok_or_else(|| tr!("结束日期不合法", "End date is invalid").to_string())
    }

    fn max_runs(&self, cx: &Context<Self>) -> Result<Option<u32>, String> {
        if self.recurring {
            return Ok(None);
        }
        let value = self
            .max_runs_input
            .read(cx)
            .content()
            .trim()
            .parse::<u32>()
            .map_err(|_| {
                tr!(
                    "运行次数必须是正整数",
                    "Run count must be a positive integer"
                )
                .to_string()
            })?;
        if value == 0 {
            return Err(tr!(
                "运行次数必须是正整数",
                "Run count must be a positive integer"
            )
            .to_string());
        }
        Ok(Some(value))
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.notice = None;
        let title = self.title_input.read(cx).content().trim().to_string();
        let prompt = self.prompt_input.read(cx).value().trim().to_string();
        if title.is_empty() {
            self.error = Some(tr!("请填写任务标题", "Enter a task title").to_string());
            cx.notify();
            return;
        }
        if prompt.is_empty() {
            self.error = Some(tr!("请填写任务提示词", "Enter the task prompt").to_string());
            cx.notify();
            return;
        }
        let model = self.model.clone().or_else(|| self.active_route());
        if model.is_none() {
            self.error = Some(
                tr!(
                    "尚未配置 Agent 模型；请先在设置中添加供应商和模型",
                    "No Agent model configured; add a provider in Settings first"
                )
                .to_string(),
            );
            cx.notify();
            return;
        }
        if self.mode == ViewMode::Create {
            let max_runs = match self.max_runs(cx) {
                Ok(value) => value,
                Err(error) => {
                    self.error = Some(error);
                    cx.notify();
                    return;
                }
            };
            let end_at = match self.end_timestamp(cx) {
                Ok(value) => value,
                Err(error) => {
                    self.error = Some(error);
                    cx.notify();
                    return;
                }
            };
            let (cron, schedule_rule) = match self.build_schedule(cx) {
                Ok(value) => value,
                Err(error) => {
                    self.error = Some(error);
                    cx.notify();
                    return;
                }
            };
            let result = automation::create(
                &self.root,
                CreateAutomation {
                    title,
                    cron: Some(cron),
                    prompt,
                    recurring: Some(self.recurring),
                    max_runs,
                    end_at,
                    schedule_rule,
                    model_selection: model,
                    mode: Some(self.permission),
                    ..CreateAutomation::default()
                },
            );
            match result {
                Ok(_) => {
                    self.mode = ViewMode::List;
                    self.editing_id = None;
                    self.notice = Some(tr!("定时任务已创建", "Automation created").to_string());
                    self.reload(cx);
                }
                Err(error) => {
                    self.error = Some(format!("{error:#}"));
                    cx.notify();
                }
            }
            return;
        }

        let Some(id) = self.editing_id.clone() else {
            return;
        };
        let edit = if self.schedule_locked {
            UpdateAutomation {
                title: Some(title),
                prompt: Some(prompt),
                model_selection: Some(model),
                mode: Some(Some(self.permission)),
                ..UpdateAutomation::default()
            }
        } else {
            let max_runs = match self.max_runs(cx) {
                Ok(value) => value,
                Err(error) => {
                    self.error = Some(error);
                    cx.notify();
                    return;
                }
            };
            let end_at = match self.end_timestamp(cx) {
                Ok(value) => value,
                Err(error) => {
                    self.error = Some(error);
                    cx.notify();
                    return;
                }
            };
            let (cron, schedule_rule) = match self.build_schedule(cx) {
                Ok(value) => value,
                Err(error) => {
                    self.error = Some(error);
                    cx.notify();
                    return;
                }
            };
            UpdateAutomation {
                title: Some(title),
                cron: Some(cron),
                prompt: Some(prompt),
                model_selection: Some(model),
                mode: Some(Some(self.permission)),
                recurring: Some(self.recurring),
                max_runs: Some(max_runs),
                end_at: Some(end_at),
                schedule_rule: Some(schedule_rule),
                ..UpdateAutomation::default()
            }
        };
        match automation::update(&self.root, &id, edit) {
            Ok(Some(_)) => {
                self.mode = ViewMode::List;
                self.editing_id = None;
                self.notice = Some(tr!("定时任务已更新", "Automation updated").to_string());
                self.reload(cx);
            }
            Ok(None) => {
                self.error = Some(tr!("定时任务不存在", "Automation not found").to_string());
                cx.notify();
            }
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                cx.notify();
            }
        }
    }

    fn run_now(&mut self, id: &str, cx: &mut Context<Self>) {
        self.error = None;
        match automation::run_now(&self.root, id) {
            Ok(Some(_)) => {
                self.notice = Some(
                    tr!(
                        "已排队立即运行；Agent 空闲时会开始执行",
                        "Run queued; it will start when the Agent is idle"
                    )
                    .to_string(),
                );
            }
            Ok(None) => {
                self.error = Some(
                    tr!(
                        "任务正在运行或已有排队中的运行",
                        "The task is already running or queued"
                    )
                    .to_string(),
                );
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
        self.reload(cx);
    }

    fn toggle(&mut self, id: &str, enabled: bool, cx: &mut Context<Self>) {
        let _ = automation::set_enabled(&self.root, id, enabled);
        self.reload(cx);
    }

    fn restart(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Err(error) = automation::restart(&self.root, id) {
            self.error = Some(format!("{error:#}"));
        }
        self.reload(cx);
    }

    fn can_toggle(&self, automation: &Automation) -> bool {
        !matches!(
            automation.lifecycle_status,
            automation::LifecycleStatus::Completed | automation::LifecycleStatus::Failed
        )
    }

    fn delete(&mut self, id: &str, cx: &mut Context<Self>) {
        match automation::delete(&self.root, id) {
            Ok(_) => {
                self.pending_delete = None;
                if self.editing_id.as_deref() == Some(id) {
                    self.mode = ViewMode::List;
                    self.editing_id = None;
                }
                self.notice = Some(tr!("定时任务已删除", "Automation deleted").to_string());
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
        self.reload(cx);
    }

    fn card(&self) -> Div {
        div()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().panel))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap_3()
    }

    fn field_label(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(theme::ui_text(10.))
            .font_family(theme::MONO)
            .text_color(rgb(theme::colors().faint))
            .child(text.into())
    }

    fn text_field(&self, input: Entity<TextInput>) -> Div {
        div()
            .h(px(32.))
            .w_full()
            .flex()
            .items_center()
            .px(px(9.))
            .rounded(px(6.))
            .bg(rgb(theme::colors().bg))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .child(input)
    }

    fn action_button<F>(
        &self,
        id: impl Into<String>,
        label: impl Into<String>,
        color: u32,
        cx: &mut Context<Self>,
        on_click: F,
    ) -> AnyElement
    where
        F: Fn(&mut Self, &gpui::ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    {
        let label = label.into();
        div()
            .id(ElementId::Name(SharedString::from(id.into())))
            .h(px(26.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(theme::colors().border))
            .bg(rgb(theme::colors().panel_alt))
            .text_size(theme::ui_text(10.))
            .text_color(rgb(color))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::colors().hover)))
            .on_click(cx.listener(on_click))
            .child(label)
            .into_any_element()
    }

    fn choice<F>(
        &self,
        id: impl Into<String>,
        label: impl Into<String>,
        active: bool,
        cx: &mut Context<Self>,
        on_click: F,
    ) -> AnyElement
    where
        F: Fn(&mut Self, &gpui::ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    {
        div()
            .id(ElementId::Name(SharedString::from(id.into())))
            .h(px(27.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if active {
                theme::colors().accent
            } else {
                theme::colors().border
            }))
            .bg(rgb(if active {
                theme::colors().selection
            } else {
                theme::colors().panel
            }))
            .text_size(theme::ui_text(10.))
            .text_color(rgb(if active {
                theme::colors().accent
            } else {
                theme::colors().text
            }))
            .cursor_pointer()
            .when(active, |element| {
                element.hover(|style| style.bg(rgb(theme::colors().selection_hover)))
            })
            .when(!active, |element| {
                element.hover(|style| style.bg(rgb(theme::colors().hover)))
            })
            .on_click(cx.listener(on_click))
            .child(label.into())
            .into_any_element()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        let count = self.automations.len();
        div()
            .flex()
            .items_end()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().accent))
                            .child("AUTOMATIONS"),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(24.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(tr!("自动化任务", "Scheduled automations")),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(10.))
                            .line_height(theme::ui_text(16.))
                            .text_color(rgb(theme::colors().muted))
                            .child(tr!(
                                "按本地时区执行持久化任务；应用打开时由 Agent 运行，错过窗口不会补跑。也可以直接在对话中让 Agent 创建定时任务。",
                                "Persistent tasks run in your local timezone while OpenLiterature is open; missed windows are skipped. You can also ask the Agent in chat to create one."
                            )),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::chip(&format!("{count}/20"), theme::colors().muted))
                    .child(self.action_button(
                        "automation-refresh",
                        tr!("刷新", "Refresh"),
                        theme::colors().muted,
                        cx,
                        |this, _, _, cx| this.reload(cx),
                    ))
                    .child(self.action_button(
                        "automation-create",
                        tr!("新建任务", "New task"),
                        theme::colors().accent,
                        cx,
                        |this, _, window, cx| this.reset_form(window, cx),
                    )),
            )
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().items_center().gap_2();
        for filter in [
            StatusFilter::All,
            StatusFilter::InProgress,
            StatusFilter::Completed,
            StatusFilter::Failed,
        ] {
            row = row.child(self.choice(
                format!("automation-filter-{}", filter.label()),
                filter.label(),
                self.filter == filter,
                cx,
                move |this, _, _, cx| {
                    this.filter = filter;
                    cx.notify();
                },
            ));
        }
        row
    }

    fn render_list(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap_3();
        let visible = self
            .automations
            .iter()
            .filter(|automation| self.filter.matches(automation))
            .cloned()
            .collect::<Vec<_>>();
        if visible.is_empty() {
            let message = if self.automations.is_empty() {
                tr!(
                    "还没有定时任务。点击「新建任务」，或在对话中让 Agent 创建。",
                    "No scheduled tasks yet. Create one here or ask the Agent in chat."
                )
            } else {
                tr!("当前筛选下没有任务", "No tasks match this filter")
            };
            list = list.child(
                self.card()
                    .items_center()
                    .py(px(46.))
                    .child(ui::icon("clock", 28., theme::colors().faint))
                    .child(
                        div()
                            .text_size(theme::ui_text(11.))
                            .text_color(rgb(theme::colors().muted))
                            .child(message),
                    ),
            );
            return list;
        }
        for automation in visible {
            list = list.child(self.render_row(&automation, cx));
        }
        list
    }

    fn render_row(&self, automation: &Automation, cx: &mut Context<Self>) -> Div {
        let id = automation.automation_id.clone();
        let edit_id = id.clone();
        let run_id = id.clone();
        let toggle_id = id.clone();
        let delete_id = id.clone();
        let confirm_id = id.clone();
        let cancel_id = id.clone();
        let enabled = automation.enabled;
        let (status, color) = self.status_text(automation);
        let next = automation
            .next_run_at
            .filter(|at| *at > automation::now_ms())
            .map(|at| automation::format_timestamp(Some(at)))
            .unwrap_or_else(|| "-".to_string());
        let last = automation::format_timestamp(automation.last_run_at);
        let prompt = truncate(&automation.prompt.replace(char::is_whitespace, " "), 180);
        let mut actions = div().flex().items_center().gap_1();
        actions = actions
            .child(self.action_button(
                format!("automation-run-{id}"),
                tr!("立即运行", "Run now"),
                theme::colors().accent,
                cx,
                move |this, _, _, cx| this.run_now(&run_id, cx),
            ))
            .child(self.action_button(
                format!("automation-edit-{id}"),
                tr!("编辑", "Edit"),
                theme::colors().text,
                cx,
                move |this, _, window, cx| this.open_edit(&edit_id, window, cx),
            ));
        if automation.lifecycle_status == automation::LifecycleStatus::Failed {
            let restart_id = id.clone();
            actions = actions.child(self.action_button(
                format!("automation-restart-{id}"),
                tr!("重试", "Retry"),
                theme::colors().accent,
                cx,
                move |this, _, _, cx| this.restart(&restart_id, cx),
            ));
        } else if self.can_toggle(automation) {
            actions = actions.child(self.action_button(
                format!("automation-toggle-{id}"),
                if enabled {
                    tr!("暂停", "Pause")
                } else {
                    tr!("恢复", "Resume")
                },
                theme::colors().muted,
                cx,
                move |this, _, _, cx| this.toggle(&toggle_id, !enabled, cx),
            ));
        }
        if self.pending_delete.as_deref() == Some(id.as_str()) {
            actions = actions
                .child(self.action_button(
                    format!("automation-delete-confirm-{id}"),
                    tr!("确认删除", "Delete"),
                    theme::colors().red,
                    cx,
                    move |this, _, _, cx| this.delete(&confirm_id, cx),
                ))
                .child(self.action_button(
                    format!("automation-delete-cancel-{id}"),
                    tr!("取消", "Cancel"),
                    theme::colors().muted,
                    cx,
                    move |this, _, _, cx| {
                        this.pending_delete = None;
                        cx.notify();
                    },
                ));
        } else {
            actions = actions.child(self.action_button(
                format!("automation-delete-{id}"),
                tr!("删除", "Delete"),
                theme::colors().red,
                cx,
                move |this, _, _, cx| {
                    this.pending_delete = Some(cancel_id.clone());
                    cx.notify();
                },
            ));
        }
        let _ = delete_id;
        self.card()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .mt(px(5.))
                            .rounded_full()
                            .bg(rgb(color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(theme::ui_text(14.))
                                    .font_weight(theme::semibold())
                                    .text_color(rgb(theme::colors().text_strong))
                                    .child(truncate(&automation.title, 120)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(ui::chip(status, color))
                                    .child(
                                        div()
                                            .text_size(theme::ui_text(10.5))
                                            .text_color(rgb(theme::colors().accent))
                                            .child(automation::describe_schedule(automation)),
                                    )
                                    .when(automation.target_conversation().is_some(), |row| {
                                        row.child(ui::chip(
                                            tr!("对话创建", "From chat"),
                                            theme::colors().purple,
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .line_height(theme::ui_text(15.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(prompt),
                            ),
                    )
                    .child(actions),
            )
            .child(ui::divider())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .text_size(theme::ui_text(9.5))
                    .text_color(rgb(theme::colors().faint))
                    .child(format!("{} {}", tr!("下次", "Next"), next))
                    .child(format!("{} {}", tr!("上次", "Last"), last))
                    .child(format!(
                        "{} {}",
                        tr!("运行次数", "Runs"),
                        automation.run_count
                    ))
                    .when(automation.is_one_shot(), |row| {
                        row.child(tr!("单次任务", "One-shot"))
                    })
                    .when(!automation.recurring && !automation.is_one_shot(), |row| {
                        row.child(format!(
                            "{} {}/{}",
                            tr!("有限次数", "Finite"),
                            automation.scheduled_run_count,
                            automation.max_runs.unwrap_or(1)
                        ))
                    }),
            )
    }

    fn render_editor_header(&self, automation: Option<&Automation>, cx: &mut Context<Self>) -> Div {
        let mut actions = div().flex().items_center().gap_2();
        if let Some(automation) = automation {
            let id = automation.automation_id.clone();
            let run_id = id.clone();
            let toggle_id = id.clone();
            let delete_id = id.clone();
            let enabled = automation.enabled;
            let (status, color) = self.status_text(automation);
            actions = actions
                .child(ui::chip(status, color))
                .child(format!("{} {}", tr!("运行", "Runs"), automation.run_count).into_element())
                .child(self.action_button(
                    format!("automation-editor-run-{id}"),
                    tr!("立即运行", "Run now"),
                    theme::colors().accent,
                    cx,
                    move |this, _, _, cx| this.run_now(&run_id, cx),
                ));
            if automation.lifecycle_status == automation::LifecycleStatus::Failed {
                let restart_id = id.clone();
                actions = actions.child(self.action_button(
                    format!("automation-editor-restart-{id}"),
                    tr!("重试", "Retry"),
                    theme::colors().accent,
                    cx,
                    move |this, _, _, cx| this.restart(&restart_id, cx),
                ));
            } else if self.can_toggle(automation) {
                actions = actions.child(self.action_button(
                    format!("automation-editor-toggle-{id}"),
                    if enabled {
                        tr!("暂停", "Pause")
                    } else {
                        tr!("恢复", "Resume")
                    },
                    theme::colors().muted,
                    cx,
                    move |this, _, _, cx| this.toggle(&toggle_id, !enabled, cx),
                ));
            }
            if self.pending_delete.as_deref() == Some(id.as_str()) {
                actions = actions
                    .child(self.action_button(
                        format!("automation-editor-delete-confirm-{id}"),
                        tr!("确认删除", "Delete"),
                        theme::colors().red,
                        cx,
                        move |this, _, _, cx| this.delete(&delete_id, cx),
                    ))
                    .child(self.action_button(
                        format!("automation-editor-delete-cancel-{id}"),
                        tr!("取消", "Cancel"),
                        theme::colors().muted,
                        cx,
                        |this, _, _, cx| {
                            this.pending_delete = None;
                            cx.notify();
                        },
                    ));
            } else {
                actions = actions.child(self.action_button(
                    format!("automation-editor-delete-{id}"),
                    tr!("删除", "Delete"),
                    theme::colors().red,
                    cx,
                    move |this, _, _, cx| {
                        this.pending_delete = Some(delete_id.clone());
                        cx.notify();
                    },
                ));
            }
        }
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(self.action_button(
                "automation-back",
                tr!("返回", "Back"),
                theme::colors().muted,
                cx,
                |this, _, _, cx| {
                    this.mode = ViewMode::List;
                    this.editing_id = None;
                    this.runs.clear();
                    this.error = None;
                    cx.notify();
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(theme::ui_text(9.))
                            .font_family(theme::MONO)
                            .text_color(rgb(theme::colors().accent))
                            .child("AUTOMATION"),
                    )
                    .child(
                        div()
                            .text_size(theme::ui_text(20.))
                            .font_weight(theme::semibold())
                            .text_color(rgb(theme::colors().text_strong))
                            .child(if let Some(automation) = automation {
                                automation.title.clone()
                            } else {
                                tr!("新建定时任务", "New scheduled task").to_string()
                            }),
                    ),
            )
            .child(actions)
    }

    fn render_editor_tabs(&self, cx: &mut Context<Self>) -> Div {
        let mut tabs = div().flex().items_center().gap_1();
        for (tab, label) in [
            (EditorTab::Settings, tr!("设置", "Settings")),
            (EditorTab::History, tr!("运行历史", "Run history")),
        ] {
            tabs = tabs.child(self.choice(
                format!("automation-tab-{label}"),
                label,
                self.editor_tab == tab,
                cx,
                move |this, _, _, cx| {
                    this.editor_tab = tab;
                    cx.notify();
                },
            ));
        }
        tabs
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> Div {
        let mut form = div().flex().flex_col().gap_3();
        form = form
            .child(
                self.card()
                    .child(self.field_label(tr!("任务", "TASK")))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(tr!("标题", "Title"))
                            .child(self.text_field(self.title_input.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(tr!("提示词", "Prompt"))
                            .child(
                                div()
                                    .min_h(px(92.))
                                    .w_full()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(rgb(theme::colors().border))
                                    .bg(rgb(theme::colors().bg))
                                    .p(px(8.))
                                    .child(
                                        Textarea::new(&self.prompt_input)
                                            .appearance(false)
                                            .bordered(false)
                                            .h_full()
                                            .w_full()
                                            .text_size(theme::ui_text(11.))
                                            .line_height(theme::ui_text(17.)),
                                    ),
                            ),
                    ),
            )
            .child(
                self.card()
                    .child(self.field_label(tr!("调度", "SCHEDULE")))
                    .when(self.schedule_locked, |card| {
                        card.child(
                            div()
                                .rounded(px(6.))
                                .bg(rgb(theme::colors().warning_bg))
                                .border_1()
                                .border_color(rgb(theme::colors().warning_border))
                                .p(px(10.))
                                .text_size(theme::ui_text(10.))
                                .text_color(rgb(theme::colors().text))
                                .child(tr!(
                                    "此任务由对话创建并绑定到原会话。管理页保留它的调度；如需改频率，请让 Agent 用 CronUpdate 修改。",
                                    "This task was created in chat and is bound to that conversation. Its schedule is preserved here; ask the Agent to change it with CronUpdate."
                                )),
                        )
                    })
                    .when(!self.schedule_locked, |mut card| {
                        let mut frequencies = div().flex().items_center().gap_1().flex_wrap();
                        for frequency in [
                            Frequency::Hourly,
                            Frequency::Daily,
                            Frequency::Weekdays,
                            Frequency::Weekly,
                            Frequency::Monthly,
                            Frequency::Custom,
                        ] {
                            frequencies = frequencies.child(self.choice(
                                format!("automation-frequency-{}", frequency.label()),
                                frequency.label(),
                                self.frequency == frequency,
                                cx,
                                move |this, _, _, cx| {
                                    this.frequency = frequency;
                                    cx.notify();
                                },
                            ));
                        }
                        card = card.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(self.field_label(tr!("频率", "FREQUENCY")))
                                .child(frequencies),
                        );
                        if matches!(
                            self.frequency,
                            Frequency::Daily
                                | Frequency::Weekdays
                                | Frequency::Weekly
                                | Frequency::Monthly
                        ) {
                            card = card.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(tr!("时间", "Time"))
                                    .child(div().w(px(120.)).child(self.text_field(self.time_input.clone()))),
                            );
                        }
                        if self.frequency == Frequency::Weekly {
                            card = card.child(self.weekday_picker(false, cx));
                        }
                        if self.frequency == Frequency::Monthly {
                            card = card.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(tr!("每月日期", "Day of month"))
                                    .child(div().w(px(120.)).child(self.text_field(self.day_input.clone()))),
                            );
                        }
                        if self.frequency == Frequency::Custom {
                            card = card.child(self.custom_schedule_editor(cx));
                        }
                        card.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(tr!("重复", "Repeat"))
                                .child(self.choice(
                                    "automation-repeat-infinite",
                                    tr!("无限重复", "Indefinitely"),
                                    self.recurring,
                                    cx,
                                    |this, _, _, cx| {
                                        this.recurring = true;
                                        cx.notify();
                                    },
                                ))
                                .child(self.choice(
                                    "automation-repeat-finite",
                                    tr!("运行有限次", "Finite runs"),
                                    !self.recurring,
                                    cx,
                                    |this, _, _, cx| {
                                        this.recurring = false;
                                        cx.notify();
                                    },
                                ))
                                .when(!self.recurring, |row| {
                                    row.child(
                                        div()
                                            .w(px(90.))
                                            .child(self.text_field(self.max_runs_input.clone())),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(tr!("结束", "Ends"))
                                .child(self.choice(
                                    "automation-never-ends",
                                    tr!("永不结束", "Never"),
                                    !self.ends,
                                    cx,
                                    |this, _, _, cx| {
                                        this.ends = false;
                                        cx.notify();
                                    },
                                ))
                                .child(self.choice(
                                    "automation-has-end",
                                    tr!("指定日期", "On date"),
                                    self.ends,
                                    cx,
                                    |this, _, _, cx| {
                                        this.ends = true;
                                        cx.notify();
                                    },
                                ))
                                .when(self.ends, |row| {
                                    row.child(
                                        div()
                                            .w(px(140.))
                                            .child(self.text_field(self.end_input.clone())),
                                    )
                                }),
                        )
                    }),
            )
            .child(
                self.card()
                    .child(self.field_label(tr!("执行", "EXECUTION")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(tr!("模型", "Model"))
                            .child(self.choice(
                                "automation-model-menu",
                                format!("{} ▾", self.selected_model_label()),
                                self.model_menu_open,
                                cx,
                                |this, _, _, cx| {
                                    this.model_menu_open = !this.model_menu_open;
                                    this.permission_menu_open = false;
                                    cx.notify();
                                },
                            )),
                    )
                    .when(self.model_menu_open, |card| {
                        let mut menu = div()
                            .id("automation-model-options")
                            .flex()
                            .flex_col()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(theme::colors().bg))
                            .max_h(px(220.))
                            .overflow_y_scroll();
                        for (selection, label) in self.model_options() {
                            let selected = self.model.as_ref() == Some(&selection);
                            menu = menu.child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "automation-model-{}-{}",
                                        selection.provider_id, selection.model_id
                                    ))))
                                    .h(px(28.))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .text_size(theme::ui_text(10.5))
                                    .text_color(rgb(if selected {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().text
                                    }))
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.model = Some(selection.clone());
                                        this.model_menu_open = false;
                                        cx.notify();
                                    }))
                                    .child(label)
                                    .when(selected, |row| {
                                        row.child(ui::icon("check", 10., theme::colors().accent))
                                    }),
                            );
                        }
                        if self.model_options().is_empty() {
                            menu = menu.child(
                                div()
                                    .px(px(9.))
                                    .py(px(10.))
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().muted))
                                    .child(tr!("尚未配置模型", "No models configured")),
                            );
                        }
                        card.child(menu)
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(tr!("权限", "Permission"))
                            .child(self.choice(
                                "automation-permission-menu",
                                self.permission.label(),
                                self.permission_menu_open,
                                cx,
                                |this, _, _, cx| {
                                    this.permission_menu_open = !this.permission_menu_open;
                                    this.model_menu_open = false;
                                    cx.notify();
                                },
                            )),
                    )
                    .when(self.permission_menu_open, |card| {
                        let mut menu = div()
                            .flex()
                            .flex_col()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(theme::colors().border))
                            .bg(rgb(theme::colors().bg));
                        for mode in [
                            PermissionMode::ReadOnly,
                            PermissionMode::WorkspaceWrite,
                            PermissionMode::FullAccess,
                        ] {
                            let selected = self.permission == mode;
                            menu = menu.child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "automation-permission-{}",
                                        mode.key()
                                    ))))
                                    .h(px(30.))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .text_size(theme::ui_text(10.5))
                                    .text_color(rgb(if selected {
                                        theme::colors().accent
                                    } else {
                                        theme::colors().text
                                    }))
                                    .hover(|style| style.bg(rgb(theme::colors().hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.permission = mode;
                                        this.permission_menu_open = false;
                                        cx.notify();
                                    }))
                                    .child(mode.label())
                                    .when(selected, |row| {
                                        row.child(ui::icon("check", 10., theme::colors().accent))
                                    }),
                            );
                        }
                        card.child(menu)
                    }),
            );
        if let Some(error) = &self.error {
            form = form.child(
                div()
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .p(px(10.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        }
        form.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.action_button(
                    "automation-save",
                    if self.mode == ViewMode::Create {
                        tr!("创建任务", "Create task")
                    } else {
                        tr!("保存修改", "Save changes")
                    },
                    theme::colors().accent,
                    cx,
                    |this, _, _, cx| this.submit(cx),
                ))
                .child(self.action_button(
                    "automation-cancel",
                    tr!("取消", "Cancel"),
                    theme::colors().muted,
                    cx,
                    |this, _, _, cx| {
                        this.mode = ViewMode::List;
                        this.editing_id = None;
                        this.error = None;
                        cx.notify();
                    },
                )),
        )
    }

    fn weekday_picker(&self, custom: bool, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().items_center().gap_1().flex_wrap();
        for day in [1u32, 2, 3, 4, 5, 6, 0] {
            let mut selected = self.weekdays.contains(&day);
            if !selected && self.weekdays.is_empty() {
                selected = day == 1;
            }
            row = row.child(self.choice(
                format!("automation-weekday-{day}"),
                match day {
                    1 => tr!("一", "Mon"),
                    2 => tr!("二", "Tue"),
                    3 => tr!("三", "Wed"),
                    4 => tr!("四", "Thu"),
                    5 => tr!("五", "Fri"),
                    6 => tr!("六", "Sat"),
                    _ => tr!("日", "Sun"),
                },
                selected,
                cx,
                move |this, _, _, cx| {
                    if this.weekdays.contains(&day) {
                        if this.weekdays.len() > 1 {
                            this.weekdays.retain(|candidate| *candidate != day);
                        }
                    } else {
                        this.weekdays.push(day);
                    }
                    this.weekdays.sort_unstable();
                    cx.notify();
                },
            ));
        }
        let _ = custom;
        row
    }

    fn custom_schedule_editor(&self, cx: &mut Context<Self>) -> Div {
        let mut rows = div().flex().flex_col().gap_3();
        let mut units = div().flex().items_center().gap_1().flex_wrap();
        for unit in [
            ScheduleUnit::Minute,
            ScheduleUnit::Hourly,
            ScheduleUnit::Daily,
            ScheduleUnit::Weekly,
            ScheduleUnit::Monthly,
            ScheduleUnit::Yearly,
        ] {
            units = units.child(self.choice(
                format!("automation-unit-{}", unit.key()),
                match unit {
                    ScheduleUnit::Minute => tr!("分钟", "minutes"),
                    ScheduleUnit::Hourly => tr!("小时", "hours"),
                    ScheduleUnit::Daily => tr!("天", "days"),
                    ScheduleUnit::Weekly => tr!("周", "weeks"),
                    ScheduleUnit::Monthly => tr!("月", "months"),
                    ScheduleUnit::Yearly => tr!("年", "years"),
                },
                self.custom_unit == unit,
                cx,
                move |this, _, _, cx| {
                    this.custom_unit = unit;
                    cx.notify();
                },
            ));
        }
        rows = rows.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(tr!("每隔", "Every"))
                .child(
                    div()
                        .w(px(80.))
                        .child(self.text_field(self.interval_input.clone())),
                )
                .child(units),
        );
        if self.custom_unit == ScheduleUnit::Weekly
            || (self.custom_unit == ScheduleUnit::Monthly
                && self.custom_monthly_mode == MonthlyMode::Weekday)
        {
            rows = rows.child(self.weekday_picker(true, cx));
        }
        if self.custom_unit == ScheduleUnit::Monthly {
            let date = MonthlyMode::Date;
            let weekday = MonthlyMode::Weekday;
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.choice(
                        "automation-monthly-date",
                        tr!("按日期", "By date"),
                        self.custom_monthly_mode == date,
                        cx,
                        move |this, _, _, cx| {
                            this.custom_monthly_mode = date;
                            cx.notify();
                        },
                    ))
                    .child(self.choice(
                        "automation-monthly-weekday",
                        tr!("按星期", "By weekday"),
                        self.custom_monthly_mode == weekday,
                        cx,
                        move |this, _, _, cx| {
                            this.custom_monthly_mode = weekday;
                            cx.notify();
                        },
                    )),
            );
            if self.custom_monthly_mode == MonthlyMode::Date {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(tr!("日期（可逗号分隔）", "Days (comma separated)"))
                        .child(
                            div()
                                .w(px(160.))
                                .child(self.text_field(self.day_input.clone())),
                        ),
                );
            }
        }
        if self.custom_unit == ScheduleUnit::Yearly {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(tr!("月", "Month"))
                    .child(
                        div()
                            .w(px(70.))
                            .child(self.text_field(self.month_input.clone())),
                    )
                    .child(tr!("日", "Day"))
                    .child(
                        div()
                            .w(px(70.))
                            .child(self.text_field(self.day_input.clone())),
                    ),
            );
        }
        rows
    }

    fn render_history(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap_2();
        if self.runs.is_empty() {
            return self.card().child(
                div()
                    .py(px(24.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().muted))
                    .child(tr!("还没有运行记录", "No runs yet")),
            );
        }
        for run in self.runs.iter().take(80) {
            let (status, color) = run_status(run);
            let trigger = match run.trigger {
                Trigger::Schedule => tr!("定时", "Scheduled"),
                Trigger::Manual => tr!("立即运行", "Manual"),
            };
            let error = run
                .error
                .as_deref()
                .map(|error| truncate(error, 180))
                .unwrap_or_default();
            list = list.child(
                self.card()
                    .py(px(10.))
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::chip(status, color))
                            .child(ui::chip(trigger, theme::colors().muted))
                            .child(
                                div()
                                    .text_size(theme::ui_text(10.))
                                    .text_color(rgb(theme::colors().text))
                                    .child(automation::format_timestamp(run.scheduled_at)),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(theme::ui_text(9.5))
                                    .text_color(rgb(theme::colors().faint))
                                    .child(run.run_id.clone()),
                            ),
                    )
                    .when(!error.is_empty(), |card| {
                        card.child(
                            div()
                                .text_size(theme::ui_text(9.5))
                                .text_color(rgb(theme::colors().red))
                                .child(error),
                        )
                    })
                    .when(run.session_id.is_some(), |card| {
                        card.child(
                            div()
                                .text_size(theme::ui_text(9.5))
                                .text_color(rgb(theme::colors().muted))
                                .child(format!(
                                    "{} {}",
                                    tr!("会话", "Conversation"),
                                    run.session_id.clone().unwrap_or_default()
                                )),
                        )
                    }),
            );
        }
        let _ = cx;
        list
    }

    fn render_editor(&mut self, automation: Option<Automation>, cx: &mut Context<Self>) -> Div {
        let mut page = div().flex().flex_col().gap_3();
        page = page.child(self.render_editor_header(automation.as_ref(), cx));
        if automation.is_some() {
            page = page.child(self.render_editor_tabs(cx));
        }
        if automation.is_some() && self.editor_tab == EditorTab::History {
            page.child(self.render_history(cx))
        } else {
            page.child(self.render_settings(cx))
        }
    }
}

impl Render for AutomationPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut status = div().flex().flex_col().gap_2();
        if let Some(notice) = &self.notice {
            status = status.child(
                div()
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().selection))
                    .p(px(9.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().accent))
                    .child(notice.clone()),
            );
        }
        if let Some(error) = &self.error {
            status = status.child(
                div()
                    .rounded(px(6.))
                    .bg(rgb(theme::colors().warning_bg))
                    .border_1()
                    .border_color(rgb(theme::colors().warning_border))
                    .p(px(9.))
                    .text_size(theme::ui_text(10.))
                    .text_color(rgb(theme::colors().red))
                    .child(error.clone()),
            );
        }
        let editing = self
            .editing_id
            .as_deref()
            .and_then(|id| {
                self.automations
                    .iter()
                    .find(|item| item.automation_id == id)
            })
            .cloned();
        let body = match self.mode {
            ViewMode::List => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.render_header(cx))
                .child(self.render_filters(cx))
                .child(self.render_list(cx)),
            ViewMode::Create => self.render_editor(None, cx),
            ViewMode::Edit => self.render_editor(editing, cx),
        };
        div()
            .id("automation-page")
            .flex()
            .flex_col()
            .items_center()
            .flex_1()
            .min_h(px(0.))
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(theme::colors().bg))
            .child(
                div()
                    .w_full()
                    .max_w(px(1040.))
                    .flex_shrink_0()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(status)
                    .child(body),
            )
    }
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut output = text.chars().take(limit).collect::<String>();
    output.push('…');
    output
}

fn parse_time_value(value: &str) -> Option<(u32, u32)> {
    let (hour, minute) = value.trim().split_once(':')?;
    let hour = hour.trim().parse::<u32>().ok()?;
    let minute = minute.trim().parse::<u32>().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some((hour, minute))
}

fn parse_time_from_cron(cron: &str) -> Option<(u32, u32)> {
    let parts = cron.split_whitespace().collect::<Vec<_>>();
    if parts.len() != 5 {
        return None;
    }
    Some((parts[1].parse::<u32>().ok()?, parts[0].parse::<u32>().ok()?))
}

struct ParsedCron {
    frequency: Frequency,
    weekdays: Vec<u32>,
    custom_unit: ScheduleUnit,
    interval: u32,
    day: u32,
}

fn parse_cron_for_editor(cron: &str) -> Option<ParsedCron> {
    let parts = cron.split_whitespace().collect::<Vec<_>>();
    if parts.len() != 5 {
        return None;
    }
    let minute = parts[0].parse::<u32>().ok();
    let hour = parts[1].parse::<u32>().ok();
    let day = parts[2].parse::<u32>().ok().unwrap_or(1);
    let fallback = || ParsedCron {
        frequency: Frequency::Daily,
        weekdays: vec![1],
        custom_unit: ScheduleUnit::Daily,
        interval: 1,
        day,
    };
    if let Some(step) = parts[0]
        .strip_prefix("*/")
        .and_then(|value| value.parse::<u32>().ok())
        && parts[1..].iter().all(|part| *part == "*")
    {
        return Some(ParsedCron {
            frequency: Frequency::Custom,
            weekdays: vec![1],
            custom_unit: ScheduleUnit::Minute,
            interval: step,
            day,
        });
    }
    let (Some(_minute), Some(_hour)) = (minute, hour) else {
        return Some(fallback());
    };
    if parts[2] == "*" && parts[3] == "*" && parts[4] == "*" {
        return Some(ParsedCron {
            frequency: Frequency::Daily,
            weekdays: vec![1],
            custom_unit: ScheduleUnit::Daily,
            interval: 1,
            day,
        });
    }
    if parts[2] == "*" && parts[3] == "*" && parts[4] == "1-5" {
        return Some(ParsedCron {
            frequency: Frequency::Weekdays,
            weekdays: vec![1],
            custom_unit: ScheduleUnit::Daily,
            interval: 1,
            day,
        });
    }
    if parts[2] == "*" && parts[3] == "*" && parts[4] != "*" {
        let weekdays = parts[4]
            .split(',')
            .filter_map(|value| value.parse::<u32>().ok())
            .collect::<Vec<_>>();
        if !weekdays.is_empty() {
            return Some(ParsedCron {
                frequency: Frequency::Weekly,
                weekdays,
                custom_unit: ScheduleUnit::Weekly,
                interval: 1,
                day,
            });
        }
    }
    if parts[3] == "*" && parts[4] == "*" {
        return Some(ParsedCron {
            frequency: Frequency::Monthly,
            weekdays: vec![1],
            custom_unit: ScheduleUnit::Monthly,
            interval: 1,
            day,
        });
    }
    Some(fallback())
}

fn run_status(run: &AutomationRun) -> (&'static str, u32) {
    if run.dispatch_status == RunDispatchStatus::Skipped {
        return (tr!("已跳过", "Skipped"), theme::colors().yellow);
    }
    if run.dispatch_status == RunDispatchStatus::FailedToDispatch {
        return (tr!("派发失败", "Dispatch failed"), theme::colors().red);
    }
    match run.outcome {
        Some(RunOutcome::Succeeded) => (tr!("成功", "Succeeded"), theme::colors().green),
        Some(RunOutcome::Failed) => (tr!("失败", "Failed"), theme::colors().red),
        Some(RunOutcome::Stopped) => (tr!("已停止", "Stopped"), theme::colors().yellow),
        Some(RunOutcome::Running) => (tr!("运行中", "Running"), theme::colors().accent),
        None => (tr!("已派发", "Dispatched"), theme::colors().accent),
    }
}

#[allow(dead_code)]
fn _json_value(_value: Value) {}
