//! 与日历和待办页共用来源、去重规则和行顺序。所有时刻按本机时区展示。
use super::*;
use crate::{calendar_ui::Source, model::TodoItem};
use chrono::{NaiveDate, NaiveTime};

#[derive(Clone)]
pub(super) enum Focus {
    Calendar(NaiveDate, String),
    Task {
        kind: u8,
        index: usize,
        text: String,
    },
}

#[derive(Clone)]
pub(super) struct Plan {
    pub start: i64,
    pub end: Option<i64>,
    pub category: &'static str,
    pub title: String,
    pub place: String,
    pub untimed: bool,
    pub target: Focus,
}

impl Plan {
    pub fn active(&self, at: i64) -> bool {
        !self.untimed && self.start <= at && self.end.is_some_and(|end| at < end)
    }

    pub fn relevant(&self, at: i64) -> bool {
        if self.untimed {
            return self.end.is_none_or(|end| at < end);
        }
        self.start >= at || self.active(at)
    }

    pub fn stamp(&self, now: i64) -> String {
        if self.untimed && self.end.is_none() {
            return "未定时".into();
        }
        let date = local(self.start);
        let prefix = if date.date_naive() > local(now).date_naive() {
            "明天 "
        } else {
            ""
        };
        if self.untimed {
            format!("{prefix}全天")
        } else {
            format!("{prefix}{}", date.format("%H:%M"))
        }
    }

    pub fn tint(&self) -> Color32 {
        match self.category {
            "课程" => theme::CYAN,
            "考试" => theme::RED,
            "运动" | "待办" | "NOS 待办" => theme::GREEN,
            "餐单" | "事项" => SUN,
            _ => Color32::from_rgb(180, 161, 252),
        }
    }
}

pub(super) struct Agenda {
    pub key: (i64, bool, bool, bool),
    pub refreshed: f64,
    pub plans: Vec<Plan>,
}

fn midnight(day: NaiveDate) -> Option<i64> {
    day.and_hms_opt(0, 0, 0)?
        .and_local_timezone(Local)
        .earliest()
        .map(|t| t.timestamp())
}

impl Agenda {
    fn add_task(
        &mut self,
        task: &TodoItem,
        kind: u8,
        index: usize,
        day: NaiveDate,
        date_only: bool,
    ) {
        let day_text = day.to_string();
        if !task.scheduled_on(&day_text) || task.done_for(&day_text) {
            return;
        }
        let now = self.key.0;
        let mut start = now;
        let mut end = None;
        let mut untimed = true;
        if let Some(due) = task.due.as_deref().filter(|s| !s.is_empty()) {
            if !task.is_repeating() && due.get(..10) != Some(day_text.as_str()) {
                return;
            }
            let time = due
                .get(11..16)
                .and_then(|s| NaiveTime::parse_from_str(s, "%H:%M").ok());
            if let Some(time) = time.filter(|_| !date_only) {
                let Some(at) = day.and_time(time).and_local_timezone(Local).earliest() else {
                    return;
                };
                start = at.timestamp();
                untimed = false;
            } else {
                let Some(at) = midnight(day) else { return };
                start = at;
                end = day.succ_opt().and_then(midnight);
            }
        } else if day != local(now).date_naive() {
            return;
        }
        if start > now + 86400 {
            return;
        }
        let category = match kind {
            1 => "NOS 待办",
            2 => "事项",
            _ => "待办",
        };
        self.plans.push(Plan {
            start,
            end,
            title: task.text.clone(),
            category,
            untimed,
            place: String::new(),
            target: Focus::Task {
                kind,
                index,
                text: task.text.clone(),
            },
        });
    }
}

impl App {
    pub(super) fn timeline_agenda(&self, key: (i64, bool, bool, bool), refreshed: f64) -> Agenda {
        let (now, calendar, tasks, nos) = key;
        let today = local(now).date_naive();
        let last = local(now + 86400).date_naive();
        let mut result = Agenda {
            key,
            refreshed,
            plans: vec![],
        };
        let mut seen = std::collections::HashSet::new();
        let nos_rows = if tasks && nos {
            self.nos_task_rows(&today.to_string())
        } else {
            vec![]
        };
        for day in today.iter_days().take_while(|d| *d <= last) {
            if calendar {
                for entry in self.calendar_entries(day) {
                    if entry
                        .sources
                        .iter()
                        .all(|s| matches!(s, Source::NosBreak) || !nos && matches!(s, Source::Nos))
                    {
                        continue;
                    }
                    let event = entry.event;
                    let id = crate::calendar_ui::entry_key(event);
                    if event.start > now + 86400
                        || crate::calendar_ui::has_ended(event, now)
                        || !seen.insert(id.clone())
                    {
                        continue;
                    }
                    // 同一个事件也可能先由日历源提供，按日历的去重键找回 NOS 教室与类型。
                    let source = if nos && entry.sources.contains(&Source::Nos) {
                        self.nos_agenda.as_ref().and_then(|agenda| {
                            agenda.events.iter().find(|e| {
                                !e.is_break()
                                    && !e.is_todo()
                                    && (event.uid.strip_prefix("nos-") == Some(e.uid.as_str())
                                        || e.title.trim() == event.title.trim()
                                            && e.start_at() == Some(event.start))
                            })
                        })
                    } else {
                        None
                    };
                    // NOS 同一事项可能同时出现在日程和生活快照。以生活快照的完成状态为准。
                    if let Some(matter) = source.filter(|e| e.kind == "matter") {
                        let in_tasks = tasks
                            && self.nos_life.as_ref().is_some_and(|life| {
                                life.matters.iter().any(|row| {
                                    matter.uid.strip_prefix("nos-matter-") == Some(row.id.as_str())
                                })
                            });
                        if (in_tasks || matter.status == "finished") && entry.sources.len() == 1 {
                            continue;
                        }
                    }
                    let category = match source.map(|e| e.kind.as_str()) {
                        Some("course") => "课程",
                        Some("exam") => "考试",
                        Some("meeting") => "会议",
                        Some("meal") => "餐单",
                        Some("workout") => "运动",
                        Some("matter") => "事项",
                        Some("care") => "定期事项",
                        Some(_) => "NOS 日程",
                        None if entry.sources.iter().any(|s| matches!(s, Source::Mail(_))) => {
                            "会议"
                        }
                        None => "日程",
                    };
                    let end = if event.all_day {
                        event.end.or_else(|| day.succ_opt().and_then(midnight))
                    } else {
                        event.end
                    };
                    result.plans.push(Plan {
                        start: event.start,
                        end,
                        category,
                        title: event.title.clone(),
                        place: source
                            .filter(|e| e.kind != "matter")
                            .map(|e| e.place())
                            .unwrap_or_default(),
                        untimed: event.all_day,
                        target: Focus::Calendar(day, id),
                    });
                }
            }
            if tasks {
                for (index, task) in self.todos.items.iter().enumerate() {
                    result.add_task(task, 0, index, day, false);
                }
                for &(task, kind, index) in &nos_rows {
                    if kind == 2
                        && self.nos_life.as_ref().is_some_and(|life| {
                            life.matters.get(index).is_some_and(|m| {
                                !m.id.is_empty()
                                    && life.todos.iter().any(|t| {
                                        t.matter_id == m.id
                                            && !t.done()
                                            && !m.due_date.is_empty()
                                            && t.due_at.starts_with(&m.due_date)
                                    })
                            })
                        })
                    {
                        continue;
                    }
                    let date_only = kind == 2
                        || self
                            .nos_life
                            .as_ref()
                            .and_then(|life| life.todos.get(index))
                            .is_some_and(|t| t.due_at.len() == 10);
                    result.add_task(task, kind, index, day, date_only);
                }
            }
        }
        result.plans.sort_by_key(|plan| (plan.untimed, plan.start));
        result
    }

    pub(super) fn open_timeline_plan(&mut self, target: Focus) {
        match target {
            Focus::Calendar(day, id) => {
                self.select_calendar_day(day);
                self.calendar.view.scroll_to_focus = !id.is_empty();
                self.calendar.view.focus = (!id.is_empty()).then_some(id);
                self.show_page(CALENDAR_PAGE);
            }
            Focus::Task { kind, index, text } => {
                let pos = if kind == 0 {
                    self.todos
                        .display_order(&self.today)
                        .into_iter()
                        .position(|i| i == index && self.todos.items[i].text == text)
                } else {
                    self.nos_task_rows(&self.today)
                        .iter()
                        .position(|(item, k, i)| *k == kind && *i == index && item.text == text)
                        .map(|n| n + self.todos.items.len())
                };
                self.show_page(TODO_PAGE);
                self.todo_view = 0;
                self.todo_first = pos.unwrap_or(0);
            }
        }
    }
}
