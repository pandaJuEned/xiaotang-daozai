//! 时光岛。海岸、昼夜动效与漫游沿用上游 v0.6.77，时间轴与安排按本机和 NOS 的时间语义绘制。
mod agenda;
mod demo;
mod motion;
mod shore;

use crate::app::{App, Env, CALENDAR_PAGE, TIME_ISLAND_PAGE, TODO_PAGE, WEATHER_PAGE};
use crate::paint::{self, Card, H};
use crate::theme::{self, W};
use crate::weather::{self, Kind};
use crate::weather_ui::{temp_text, weather_now, MOON, SNOW, SUN, SUN_LIGHT};
use agenda::{Agenda, Focus};
use chrono::{DateTime, Local, TimeZone, Timelike};
use eframe::egui::{self, Color32};
use std::f32::consts::{PI, TAU};

const LEFT: f32 = 45.;
const SPAN: f32 = 329.;
const RAIL: f32 = 158.;
const ROWS: usize = 5;
const QUARTER: i64 = 900;

#[derive(Default)]
pub(crate) struct State {
    pub(crate) demo: bool,
    pub(crate) list_page: Option<usize>,
    pub(crate) dragging: bool,
    pub(crate) preview: Option<i64>,
    sample: usize,
    agenda: Option<Agenda>,
    motion: motion::Motion,
}

impl State {
    pub fn invalidate(&mut self) {
        self.agenda = None;
    }

    pub fn leave(&mut self) {
        if self.agenda.is_some()
            || self.preview.is_some()
            || self.demo
            || self.list_page.is_some()
            || self.dragging
        {
            *self = Self::default();
        }
    }

    fn scrub(&mut self, c: &Card, now: i64, origin: i64, steps: usize) -> usize {
        let hit = c
            .hit_drag(LEFT - 8., RAIL - 12., SPAN + 16., 28., "island-timeline")
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text("左右拖动预览，每格 15 分钟。点「现在」回到实况。");
        let (pos, down) =
            c.ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
        // 从轨道按下后保持拖动，允许指针移到轨道上方、下方或面板外。
        if c.live
            && (hit.is_pointer_button_down_on() || hit.dragged() || hit.clicked() || self.dragging)
        {
            if let Some(pos) = pos {
                let ratio = ((c.to_local(pos).x - LEFT) / SPAN).clamp(0., 1.);
                let step = (ratio * steps as f32).round() as usize;
                if self.demo {
                    self.sample = step;
                } else {
                    let time = origin + step as i64 * QUARTER;
                    self.preview = (time > now).then_some(time);
                }
            }
            self.dragging = down;
            if down {
                c.ui.ctx()
                    .set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
        }
        if self.demo {
            return self.sample;
        }
        self.preview = self
            .preview
            .filter(|t| *t > now && *t <= origin + steps as i64 * QUARTER);
        self.preview
            .map_or(0, |at| ((at - origin) / QUARTER) as usize)
    }
}

fn local(at: i64) -> DateTime<Local> {
    Local
        .timestamp_opt(at, 0)
        .single()
        .unwrap_or_else(Local::now)
}

fn forecast_at(hours: &[weather::Hour], at: i64) -> Option<&weather::Hour> {
    hours
        .iter()
        .find(|h| (0..3600).contains(&at.saturating_sub(h.at)))
}

fn needs_umbrella(hours: &[weather::Hour], start: i64) -> bool {
    [start - 1800, start]
        .into_iter()
        .filter_map(|t| forecast_at(hours, t))
        .any(|h| {
            h.rain.is_some_and(|chance| chance >= 50)
                || h.code.is_some_and(|code| {
                    matches!(
                        weather::kind(code, h.day),
                        Kind::Drizzle | Kind::Rain | Kind::Shower | Kind::Thunder
                    )
                })
        })
}

fn pill(c: &Card, x: f32, width: f32, id: &str, label: &str, on: bool) -> bool {
    let hit = c
        .hit(x, 6., width, 23., id)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    c.fill(
        x,
        6.,
        width,
        23.,
        11.5,
        if on {
            paint::alpha(theme::CYAN, 0.15)
        } else if hit.hovered() {
            theme::BTN_HOVER
        } else {
            theme::BTN
        },
    );
    c.centered_text(
        x + width / 2.,
        17.5,
        label,
        10.5,
        W::Semibold,
        if on { theme::CYAN } else { theme::WHITE },
        H::Center,
    );
    hit.clicked()
}

impl App {
    pub(crate) fn page_time_island(&mut self, c: &Card, env: &Env) {
        let now = weather_now(env).div_euclid(60) * 60;
        let key = (
            now,
            self.module_on(CALENDAR_PAGE),
            self.module_on(TODO_PAGE),
            self.settings.nos_enabled,
        );
        let live = self.page == TIME_ISLAND_PAGE
            && self.open
            && c.live
            && !env.fullscreen_hidden
            && !env.screen_locked;
        if !live && self.time_island.agenda.is_none() {
            return;
        }
        if self
            .time_island
            .agenda
            .as_ref()
            .is_none_or(|a| a.key != key || env.t - a.refreshed >= 5.)
        {
            self.time_island.agenda = Some(self.timeline_agenda(key, env.t));
        }
        let weather_on = self.module_on(WEATHER_PAGE);
        let weather = self.weather.snapshot.as_ref().filter(|_| weather_on);
        let stale =
            weather.is_some_and(|s| self.weather_is_stale(s)) || self.weather.error.is_some();
        let timeline = &mut self.time_island;
        if let Some(page) = timeline.list_page.as_mut() {
            let selected = timeline.preview.unwrap_or(now);
            let data = timeline.agenda.as_ref().unwrap();
            let (close, target) = draw_list(c, data, page, now, selected);
            if close {
                timeline.list_page = None;
            }
            if let Some(target) = target {
                self.open_timeline_plan(target);
            }
            return;
        }

        let demo_text = if timeline.demo { "退出" } else { "漫游" };
        if pill(c, 308., 42., "island-demo", demo_text, timeline.demo) {
            timeline.demo = !timeline.demo;
            timeline.sample = 0;
            timeline.preview = None;
            timeline.dragging = false;
        }
        if !timeline.demo
            && pill(
                c,
                78.,
                40.,
                "island-now",
                "现在",
                timeline.preview.is_none(),
            )
        {
            timeline.preview = None;
        }
        let demo = timeline.demo;
        let origin = now.div_euclid(QUARTER) * QUARTER;
        let steps = if demo {
            32
        } else {
            weather::FORECAST_HOURS * 4
        };
        let step = timeline.scrub(c, now, origin, steps);
        let at = timeline.preview.unwrap_or(now);
        let clock = local(at);
        // 从当前刻度延伸到 12 小时后的末格，可能横跨 13 个整点。只用缓存中真实存在的时段。
        let hours = weather.filter(|_| !demo).map_or(&[][..], |s| {
            let end = s.hourly.partition_point(|h| h.at <= now + 12 * 3600);
            let start = s.hourly[..end].partition_point(|h| h.at <= now - 3600);
            &s.hourly[start..end]
        });
        let example = demo.then(|| demo::hour(step));
        let hourly = example.as_ref().or_else(|| forecast_at(hours, at));
        let current =
            weather.filter(|s| !demo && at == now && !stale && (-59..3600).contains(&(now - s.at)));
        let temp = current
            .map(|s| s.temp)
            .or_else(|| hourly.and_then(|h| h.temp));
        let code = current
            .map(|s| s.code)
            .or_else(|| hourly.and_then(|h| h.code));
        let rain = hourly.and_then(|h| h.rain);
        let time = if demo {
            format!("{:02}:{:02}", 14 + step / 4, step % 4 * 15)
        } else {
            clock.format("%H:%M").to_string()
        };
        let phase = hourly.map_or(clock.hour() as f32 + clock.minute() as f32 / 60., |h| {
            h.hour as f32
                + if demo {
                    (step % 4) as f32 / 4.
                } else {
                    (at - h.at) as f32 / 3600.
                }
        });
        let day = current
            .map(|s| s.day)
            .or_else(|| hourly.map(|h| h.day))
            .unwrap_or((6.0..18.0).contains(&phase));
        let kind = weather::kind(code.unwrap_or(3), day);
        let windy = current.and_then(|s| s.wind).map_or_else(
            || hourly.and_then(|h| h.wind_scale).is_some_and(|w| w >= 5),
            |w| w >= 28.8,
        );
        let sun = weather.filter(|_| !demo).and_then(|s| {
            s.sun_times
                .iter()
                .chain(&s.next_sun_times)
                .find(|d| (d.day_start..d.day_end).contains(&at))
        });
        let (light, minutes) = sun.map_or(((phase - 6.) / 12., 720.), |s| {
            let duration = (s.sunset - s.sunrise).max(1) as f32;
            ((at - s.sunrise) as f32 / duration, duration / 60.)
        });
        let animate =
            live && crate::bar_layout::animations_enabled() && c.ui.style().animation_time > 0.;
        let (scene, elapsed, delay) =
            timeline
                .motion
                .frame(motion::Scene::at(light, minutes, kind, windy), env, animate);
        if let Some(delay) = delay {
            c.ui.ctx().request_repaint_after(delay);
        }
        let ctx = c.ui.ctx();
        let layer = c.painter.layer_id();
        let begin = crate::skin_paint::shape_count(ctx, layer);
        shore::draw(&c.shifted(36., 34.).scaled(0., 0., 0.9), scene, elapsed);
        let location = if demo {
            demo::title(step)
        } else if let Some(s) = weather {
            format!(
                "{} · {}",
                s.place,
                if stale {
                    "缓存"
                } else if current.is_some() {
                    "实况"
                } else {
                    "预报"
                }
            )
        } else {
            "本机时间".into()
        };
        c.text(
            49.,
            54.,
            &c.fit(&location, 10., W::Semibold, 148.),
            10.,
            W::Semibold,
            Color32::from_rgb(205, 231, 253),
            H::Left,
        );
        let width = c.text(48., 84., &time, 29., W::Bold, Color32::WHITE, H::Left);
        if !demo && clock.date_naive() > local(now).date_naive() {
            c.text(
                55. + width,
                81.,
                "明天",
                10.,
                W::Semibold,
                SUN_LIGHT,
                H::Left,
            );
        }
        let summary = if !demo && !weather_on {
            "天气已关闭".into()
        } else if temp.is_none() && code.is_none() {
            "暂无该时段预报".into()
        } else {
            let t = temp.map(temp_text).unwrap_or_else(|| "—".into());
            let label = current
                .map(|s| s.description())
                .or_else(|| code.map(weather::describe))
                .unwrap_or("");
            format!(
                "{t}  {label}{}",
                rain.map(|n| format!("  ·  降水 {n}%")).unwrap_or_default()
            )
        };
        c.text(
            49.,
            102.,
            &c.fit(&summary, 11., W::Semibold, 150.),
            11.,
            W::Semibold,
            Color32::WHITE,
            H::Left,
        );
        let agenda = timeline.agenda.as_ref().unwrap();
        let class = agenda
            .plans
            .iter()
            .find(|p| p.category == "课程" && p.relevant(at) && !p.untimed);
        let mut jump = None;
        let mut connect = false;
        if !demo {
            let (hint, tip) = if let Some(plan) = class {
                let minutes = (plan.start - at + 59) / 60;
                let when = if plan.active(at) {
                    "上课中".into()
                } else if minutes == 0 {
                    "即将上课".into()
                } else {
                    format!("{minutes} 分钟后")
                };
                let wet = plan.start >= at && !stale && needs_umbrella(hours, plan.start);
                let place = if plan.place.is_empty() {
                    &plan.title
                } else {
                    &plan.place
                };
                let hint = format!("{}{} · {place}", if wet { "带伞 · " } else { "" }, when);
                (
                    hint,
                    format!(
                        "{}  {}  {}\n{}",
                        plan.stamp(now),
                        plan.title,
                        plan.place,
                        if wet {
                            "上课前后可能有雨，出门记得带伞"
                        } else {
                            "打开课程日程"
                        }
                    ),
                )
            } else if !self.settings.nos_enabled {
                ("连接 NOS 课表  ›".into(), "打开 NOS 连接设置".into())
            } else if !key.1 {
                ("日程已关闭".into(), "可在页面管理开启日程".into())
            } else if self.nos_error.is_some() {
                ("NOS 同步异常  ›".into(), "查看 NOS 连接状态".into())
            } else if self.nos_agenda.is_none() {
                ("等待 NOS 课表".into(), "查看 NOS 连接状态".into())
            } else {
                ("暂无后续课程".into(), "查看日程".into())
            };
            let hit = c
                .hit(45., 109., 157., 30., "island-course")
                .on_hover_text(tip)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            c.text(
                49.,
                129.,
                &c.fit(&hint, 10.5, W::Semibold, 154.),
                10.5,
                W::Semibold,
                SUN_LIGHT,
                H::Left,
            );
            if hit.clicked() {
                if let Some(plan) = class {
                    jump = Some(plan.target.clone());
                } else if !key.3 || self.nos_error.is_some() || self.nos_agenda.is_none() {
                    connect = true;
                } else if key.1 {
                    jump = Some(Focus::Calendar(clock.date_naive(), String::new()));
                } else {
                    self.settings_tab = 10;
                    self.open_settings();
                    return;
                }
            }
        } else {
            c.text(
                49.,
                129.,
                "演示场景 · 不影响实际安排",
                10.,
                W::Regular,
                SUN_LIGHT,
                H::Left,
            );
        }
        crate::skin_paint::tone_since(ctx, layer, begin, |color, _| color);
        draw_rail(c, agenda, origin, steps, step, demo);
        if demo {
            demo::strip(c, &mut timeline.sample);
        } else {
            let next = agenda.plans.iter().find(|p| p.relevant(at));
            let pending = agenda.plans.len();
            if let Some(plan) = next {
                let hit = c
                    .hit(36., 184., 269., 36., "island-next")
                    .on_hover_text(format!(
                        "{}  {}  {}",
                        plan.stamp(now),
                        plan.title,
                        plan.place
                    ))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                c.fill(
                    36.,
                    184.,
                    269.,
                    36.,
                    10.,
                    if hit.hovered() {
                        theme::BTN_HOVER
                    } else {
                        theme::CARD
                    },
                );
                c.fill(45., 192., 3., 20., 1.5, plan.tint());
                let when = if plan.active(at) {
                    "进行中".into()
                } else {
                    plan.stamp(now)
                };
                c.text(
                    56.,
                    199.,
                    &format!("{}  ·  {when}", plan.category),
                    9.5,
                    W::Semibold,
                    plan.tint(),
                    H::Left,
                );
                let text = if plan.place.is_empty() {
                    plan.title.clone()
                } else {
                    format!("{} · {}", plan.title, plan.place)
                };
                c.text(
                    56.,
                    214.,
                    &c.fit(&text, 11., W::Semibold, 239.),
                    11.,
                    W::Semibold,
                    theme::WHITE,
                    H::Left,
                );
                if hit.clicked() {
                    jump = Some(plan.target.clone());
                }
            } else {
                c.text(
                    43.,
                    206.,
                    if !key.1 && !key.2 {
                        "日程和待办均已关闭"
                    } else {
                        "这个时段没有后续安排"
                    },
                    11.,
                    W::Regular,
                    theme::GRAY,
                    H::Left,
                );
            }
            let hit = c
                .hit(310., 184., 73., 36., "island-agenda")
                .on_hover_text("查看未来 24 小时安排和未完成待办")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(
                310.,
                184.,
                73.,
                36.,
                10.,
                if hit.hovered() {
                    theme::BTN_HOVER
                } else {
                    theme::BTN
                },
            );
            c.centered_text(
                346.5,
                202.,
                &format!("安排 {pending} ›"),
                10.5,
                W::Semibold,
                theme::CYAN,
                H::Center,
            );
            if hit.clicked() {
                timeline.list_page = Some(0);
            }
        }
        if connect {
            self.settings_tab = 15;
            self.open_settings();
        }
        if let Some(target) = jump {
            self.open_timeline_plan(target);
        }
    }
}

fn draw_rail(c: &Card, agenda: &Agenda, origin: i64, steps: usize, selected: usize, demo: bool) {
    let x_at = |step: usize| LEFT + SPAN * step as f32 / steps as f32;
    c.seg((LEFT, RAIL), (LEFT + SPAN, RAIL), 1.2, theme::TRACK);
    c.seg((LEFT, RAIL), (x_at(selected), RAIL), 1.5, theme::CYAN);
    for n in 0..=steps {
        let x = x_at(n);
        let h = if n % 4 == 0 { 4. } else { 1.8 };
        c.seg(
            (x, RAIL - h),
            (x, RAIL + h),
            1.,
            if n <= selected {
                theme::CYAN
            } else {
                theme::DIM
            },
        );
        if n % 8 == 0 {
            let stamp = if demo {
                format!("{:02}:00", 14 + n / 4)
            } else if n == 0 {
                "现在".into()
            } else {
                local(origin + n as i64 * QUARTER)
                    .format("%H:%M")
                    .to_string()
            };
            c.centered_text(
                x,
                174.,
                &stamp,
                9.,
                W::Regular,
                if n == selected {
                    theme::WHITE
                } else {
                    theme::GRAY
                },
                H::Center,
            );
        }
    }
    if !demo {
        let mut last = 0.;
        for plan in agenda.plans.iter().filter(|p| {
            !p.untimed && p.start >= agenda.key.0 && p.start <= origin + steps as i64 * QUARTER
        }) {
            let x = LEFT + SPAN * (plan.start - origin) as f32 / (steps as i64 * QUARTER) as f32;
            if x - last > 4.5 {
                c.circle(x, 148.5, 1.9, plan.tint());
                last = x;
            }
        }
    }
    c.circle(x_at(selected), RAIL, 5., theme::CYAN);
    c.circle(x_at(selected), RAIL, 2.2, Color32::from_rgb(10, 25, 42));
}

fn draw_list(
    c: &Card,
    agenda: &Agenda,
    page: &mut usize,
    now: i64,
    at: i64,
) -> (bool, Option<Focus>) {
    let close = pill(c, 308., 42., "island-back", "返回", true);
    let count = agenda.plans.len();
    let pages = count.div_ceil(ROWS).max(1);
    *page = (*page).min(pages - 1);
    let scroll = c.ui.input(|i| i.raw_scroll_delta.y);
    if c.live && scroll.abs() >= 8. {
        *page = if scroll < 0. {
            (*page + 1).min(pages - 1)
        } else {
            page.saturating_sub(1)
        };
    }
    c.text(
        40.,
        46.,
        &format!("未来 24 小时与待办  ·  共 {count} 项"),
        10.5,
        W::Semibold,
        theme::GRAY,
        H::Left,
    );
    if pages > 1 {
        c.centered_text(
            331.,
            42.,
            &format!("{}/{pages}", *page + 1),
            10.,
            W::Regular,
            theme::GRAY,
            H::Center,
        );
        for (next, x, icon) in [(false, 292., "‹"), (true, 369., "›")] {
            c.centered_text(x, 42., icon, 17., W::Bold, theme::CYAN, H::Center);
            if c.hit(x - 12., 31., 24., 22., ("island-list-page", next))
                .clicked()
            {
                *page = (*page + if next { 1 } else { pages - 1 }) % pages;
            }
        }
    }
    if count == 0 {
        c.centered_text(
            209.5,
            117.,
            "暂无日程或待办",
            13.,
            W::Semibold,
            theme::GRAY,
            H::Center,
        );
    }
    for (i, p) in agenda
        .plans
        .iter()
        .skip(*page * ROWS)
        .take(ROWS)
        .enumerate()
    {
        let y = 55. + 33. * i as f32;
        let hit = c
            .hit(36., y, 347., 30., ("island-plan", i))
            .on_hover_text(format!("{}  {}  {}", p.stamp(now), p.title, p.place))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        c.fill(
            36.,
            y,
            347.,
            30.,
            8.,
            if hit.hovered() {
                theme::BTN_HOVER
            } else {
                theme::CARD
            },
        );
        let stamp = if p.active(at) {
            "进行中".into()
        } else if !p.untimed && p.start < now && matches!(p.target, Focus::Task { .. }) {
            "已逾期".into()
        } else {
            p.stamp(now)
        };
        c.centered_text(45., y + 15., &stamp, 10., W::Semibold, theme::GRAY, H::Left);
        c.centered_text(
            108.,
            y + 15.,
            p.category,
            10.,
            W::Semibold,
            p.tint(),
            H::Left,
        );
        let label = if p.place.is_empty() {
            p.title.clone()
        } else {
            format!("{} · {}", p.title, p.place)
        };
        c.centered_text(
            163.,
            y + 15.,
            &c.fit(&label, 11.5, W::Semibold, 194.),
            11.5,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        c.centered_text(368., y + 15., "›", 14., W::Semibold, theme::GRAY, H::Center);
        if hit.clicked() {
            return (true, Some(p.target.clone()));
        }
    }
    (close, None)
}
