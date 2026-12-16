//! 用量分析和额度概览共享账户选择。仅在本机读取展示型快照，不发起查询。
use super::{quota, theme, Account, Card, Color32, Provider, Snapshot, State, H, W};
use crate::quota_history::{self, History, Metric, Point, Renewal, Usage};
use chrono::{DateTime, Local};

#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    low_first: bool,
    period: usize,
    cached: Option<Cache>,
}

struct Cache {
    id: String,
    minute: i64,
    latest_at: Option<i64>,
    current: Option<Point>,
    usage: Option<Usage>,
}

impl Panel {
    // 动画期间不重复扫描整月采样。账号、快照、历史或日期变化后立即重算。
    fn update(
        &mut self,
        history: &History,
        account: &Account,
        snapshot: Option<&Snapshot>,
        now: i64,
    ) {
        let samples = history.recent(&account.id, usize::MAX);
        let latest_at = samples.last().map(|p| p.at);
        let current = snapshot
            .filter(|s| s.at > 0 && s.at <= now)
            .map(|s| point(s, account.provider));
        if self.cached.as_ref().is_some_and(|cache| {
            cache.minute == now / 60
                && cache.id == account.id
                && cache.latest_at == latest_at
                && cache.current == current
        }) {
            return;
        }
        let renewal = match account.provider {
            Provider::Xmu => Renewal::XmuWeek,
            Provider::WorkBuddy
                if snapshot.is_some_and(|s| s.plan.is_empty() || s.plan.contains("体验")) =>
            {
                Renewal::WorkBuddyMonth
            }
            _ => Renewal::Unknown,
        };
        let usage = quota_history::analyze(samples, current.as_ref(), now, renewal);
        self.cached = Some(Cache {
            id: account.id.clone(),
            minute: now / 60,
            latest_at,
            current,
            usage,
        });
    }

    pub(super) fn today(
        &mut self,
        history: &History,
        account: &Account,
        snapshot: &Snapshot,
    ) -> Option<String> {
        self.update(history, account, Some(snapshot), Local::now().timestamp());
        let data = self.cached.as_ref()?.usage.as_ref()?;
        Some(format!(
            "今日约 {}",
            number(data.spent[0]?, data.metric.unit(), true)
        ))
    }
}

/// 保留 NOS 原有的主窗口百分比。已知是周期点数时，单独保存点数供本机分析。
pub(super) fn point(snapshot: &Snapshot, provider: Provider) -> Point {
    let primary = snapshot.rings().first().copied();
    let mut sample = Point {
        at: snapshot.at,
        remaining: primary
            .map(|w| w.remaining)
            .filter(|v| v.is_finite() && (0.0..=100.0).contains(v)),
        window: primary.map(|w| w.label.clone()).unwrap_or_default(),
        seconds: primary.and_then(|w| w.seconds).filter(|s| *s > 0),
        reset: primary.and_then(|w| w.reset).filter(|t| *t > 0),
        ..Default::default()
    };
    if let Some(wallet) = snapshot.wallet.as_ref().filter(|w| !w.balances.is_empty()) {
        let b = wallet.primary();
        if b.total.is_finite() {
            sample.balance = format!("{} {}", b.currency, b.total);
        }
    } else if let Some(credits) = &snapshot.credits {
        if credits.remaining.is_finite() {
            sample.balance = format!("{} 积分", credits.remaining);
        }
    } else if let Some(relay) = &snapshot.relay {
        if let Some(a) = relay.primary() {
            if matches!(a.scope, quota::relay::Scope::Account) {
                if let Some(value) = a.remaining.filter(|v| v.is_finite()) {
                    sample.balance = format!("{} {}", value, a.unit);
                }
            } else {
                // 保留上报用的订阅文案，统计始终以主窗口为准。
                sample.balance = relay.compact();
            }
        }
    } else if provider == Provider::Kiro {
        sample.points = primary
            .and_then(|w| w.amount.as_ref())
            .map(|a| a.remaining)
            .filter(|v| v.is_finite());
        sample.reset = sample
            .reset
            .or_else(|| snapshot.kiro.as_ref()?.pools.first()?.reset);
    }
    sample
}

fn number(value: f64, unit: &str, spent: bool) -> String {
    let digits = if value.abs() >= 1_000_000. || (value != 0. && value.abs() < 0.0001) {
        format!("{value:.2e}")
    } else {
        let raw = if value != 0. && value.abs() < 0.01 {
            format!("{value:.4}")
        } else {
            format!("{value:.2}")
        };
        raw.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    match unit {
        "%" if spent => format!("{digits} 个百分点"),
        "%" => format!("{digits}%"),
        "" => digits,
        _ => format!("{digits} {unit}"),
    }
}

fn group_value(state: &State, index: usize) -> Option<(String, f64)> {
    let account = &state.config.accounts[index];
    let s = state.rows.get(&account.id)?.as_ref().ok()?;
    if state.stale.contains_key(&account.id) || s.at <= 0 {
        return None;
    }
    let p = point(s, account.provider);
    let metric = p.metric()?;
    let key = match &metric {
        Metric::Balance("元" | "USD") => metric.unit().to_owned(),
        Metric::Window { label, seconds, .. } => {
            format!("{}|{}|{:?}", metric.unit(), label, seconds)
        }
        _ => format!("{}|{}", account.provider.name(), metric.unit()),
    };
    Some((key, metric.value(&p)?))
}

/// 同类账号按可用量排序。不同单位分组，空值及刷新失败的账号置后。
fn sort_accounts(state: &State, indices: &mut [usize]) {
    let mut groups = Vec::new();
    let ranks: std::collections::HashMap<_, _> = indices
        .iter()
        .map(|&index| {
            let rank = group_value(state, index)
                .map(|(unit, value)| {
                    let group = groups.iter().position(|u| u == &unit).unwrap_or_else(|| {
                        groups.push(unit);
                        groups.len() - 1
                    });
                    (group, value)
                })
                .unwrap_or((usize::MAX, 0.));
            (index, rank)
        })
        .collect();
    indices.sort_by(|a, b| {
        ranks[a]
            .0
            .cmp(&ranks[b].0)
            .then_with(|| ranks[a].1.total_cmp(&ranks[b].1))
    });
}

pub(super) fn controls(c: &Card, state: &mut State, indices: &mut [usize]) {
    let open = state.analysis.open;
    let (hit, button) = crate::paint::capsule(
        c,
        307.,
        30.,
        72.,
        21.,
        "quota-analysis",
        Color32::from_rgb(19, 46, 43),
        theme::BTN_HOVER,
    );
    if !open {
        button.path(
            &[(315., 43.), (319., 39.), (323., 41.), (328., 35.)],
            1.4,
            theme::SOFT_GREEN,
        );
    }
    button.centered_text(
        if open { 343. } else { 350. },
        40.5,
        if open {
            "‹ 返回概览"
        } else {
            "用量分析"
        },
        10.5,
        W::Semibold,
        theme::SOFT_GREEN,
        H::Center,
    );
    if hit.clicked() {
        state.analysis.open = !open;
    }
    if !state.analysis.open {
        return;
    }
    let low = state.analysis.low_first;
    let sort = c
        .hit(42., 149., 75., 16., "quota-analysis-sort")
        .on_hover_text("仅在分析页排序。同单位、同周期内比较，未知和旧数据排在最后。");
    let tint = if low || sort.hovered() {
        theme::SOFT_GREEN
    } else {
        theme::GRAY
    };
    for i in 0..3 {
        let length = if low {
            4. + i as f32 * 3.
        } else {
            10. - i as f32 * 3.
        };
        let y = 154.5 + i as f32 * 2.5;
        c.seg((44., y), (44. + length, y), 1.1, tint);
    }
    c.centered_text(
        59.,
        157.,
        if low {
            "低余额优先"
        } else {
            "默认排序"
        },
        10.5,
        W::Semibold,
        tint,
        H::Left,
    );
    if sort.clicked() {
        state.analysis.low_first = !low;
    }
    if state.analysis.low_first {
        sort_accounts(state, indices);
    }
}

fn local_time(at: i64, day: bool) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|t| {
            t.with_timezone(&Local)
                .format(if day { "%H:%M" } else { "%m/%d %H:%M" })
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}

fn reset_hint(account: &Account, s: Option<&Snapshot>, u: &Usage, now: &DateTime<Local>) -> String {
    if let Some(reset) = u.reset {
        if reset <= now.timestamp() {
            return "已过重置时间 · 待刷新".into();
        }
        let mins = (reset - now.timestamp() + 59) / 60;
        if mins < 60 {
            return format!("{mins} 分钟后重置");
        }
        return super::reset_text(Some(reset), now);
    }
    match account.provider {
        Provider::Xmu => "每周一凌晨重新发放".into(),
        Provider::WorkBuddy => quota::workbuddy::reset_rule_text(s.map_or("", |s| &s.plan))
            .split('·')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string(),
        _ if matches!(u.metric, Metric::Window { .. }) => "重置时间未知".into(),
        _ => format!("{} 采样", local_time(u.at, false)),
    }
}

const SPANS: [&str; 3] = ["今日", "本周", "本月"];

pub(super) fn draw(c: &Card, state: &mut State, history: &History, index: usize) {
    let account = &state.config.accounts[index];
    let snap = state.rows.get(&account.id).and_then(|r| r.as_ref().ok());
    let now = Local::now();
    state
        .analysis
        .update(history, account, snap, now.timestamp());
    let data = state
        .analysis
        .cached
        .as_ref()
        .and_then(|cache| cache.usage.as_ref());
    let selected = &mut state.analysis.period;
    for (i, label) in SPANS.iter().enumerate() {
        let x = 43. + i as f32 * 112.;
        let hit = c.hit(x, 55., 108., 32., ("quota-analysis-period", i));
        if hit.clicked() {
            *selected = i;
        }
        let on = i == *selected;
        c.fill(
            x,
            55.,
            108.,
            32.,
            7.,
            if on {
                Color32::from_rgb(18, 47, 43)
            } else if hit.hovered() {
                theme::BTN_HOVER
            } else {
                Color32::from_white_alpha(15)
            },
        );
        c.centered_text(
            x + 54.,
            63.5,
            label,
            9.,
            W::Regular,
            if on { theme::SOFT_GREEN } else { theme::GRAY },
            H::Center,
        );
        let value = data
            .and_then(|u| Some(number(u.spent[i]?, u.metric.unit(), true)))
            .unwrap_or_else(|| "—".into());
        let size = (12.5 * 98. / c.text_w(&value, 12.5, W::Bold).max(98.)).max(8.);
        c.centered_text(
            x + 54.,
            77.,
            &c.fit(&value, size, W::Bold, 99.),
            size,
            W::Bold,
            if on { theme::SOFT_GREEN } else { theme::WHITE },
            H::Center,
        );
        hit.on_hover_text(format!("{label}观察到的消耗约为 {value}\n按本地时间统计，周一为每周起点。只累计同单位、同窗口下连续读数的下降，充值、重置和超过 6 小时的缺口不计。"));
    }
    let Some(u) = data else {
        c.centered_text(
            209.,
            111.,
            "暂无可用的额度记录",
            13.,
            W::Semibold,
            theme::WHITE,
            H::Center,
        );
        c.centered_text(
            209.,
            133.,
            "刷新成功后开始采样，至少两次同类读数才能统计消耗",
            10.,
            W::Regular,
            theme::GRAY,
            H::Center,
        );
        return;
    };
    let old = state.stale.contains_key(&account.id)
        || snap.is_none_or(|s| s.at != u.at)
        || now.timestamp() - u.at > 3600;
    let label = match &u.metric {
        Metric::Window { label, .. } => label.as_str(),
        Metric::Balance(_) => account.provider.name(),
    };
    let current = format!(
        "{} · {} {}",
        label,
        if old { "上次剩余" } else { "剩余" },
        number(u.current, u.metric.unit(), false)
    );
    let hint = reset_hint(account, snap, u, &now);
    c.centered_text(
        43.,
        97.,
        &c.fit(&current, 10.5, W::Semibold, 177.),
        10.5,
        W::Semibold,
        theme::WHITE,
        H::Left,
    );
    c.centered_text(
        375.,
        97.,
        &c.fit(&hint, 9.5, W::Regular, 150.),
        9.5,
        W::Regular,
        if old || u.reset.is_some_and(|r| r - now.timestamp() < 3600) {
            theme::YELLOW
        } else {
            theme::GRAY
        },
        H::Right,
    );
    c.hit(43., 90., 332., 14., "quota-analysis-legend")
        .on_hover_text(format!(
            "{current}\n{hint}\n本机记录 · {}",
            local_time(u.at, false)
        ));
    chart(c, u, *selected);
    let forecast = if old || u.reset.is_some_and(|at| at <= now.timestamp()) {
        "上次记录 · 等待刷新后再预测".into()
    } else if u.current <= 0. {
        "当前额度已用尽".into()
    } else if let Some(eta) = u.forecast.filter(|eta| *eta > now.timestamp()) {
        format!("按近期速度，预计 {} 耗尽", local_time(eta, false))
    } else {
        "暂无可靠的耗尽预测".into()
    };
    c.centered_text(127., 157., "本机采样", 9.5, W::Regular, theme::DIM, H::Left);
    c.centered_text(
        375.,
        157.,
        &c.fit(&forecast, 10., W::Semibold, 201.),
        10.,
        W::Semibold,
        if u.forecast.is_some() && !old {
            theme::YELLOW
        } else {
            theme::GRAY
        },
        H::Right,
    );
    c.hit(122.,150.,253.,14.,"quota-analysis-forecast").on_hover_text("按最近 24 小时连续记录的平均速度估算。至少 4 个样本、3 次下降并覆盖 1 小时。数据过旧、预测超过观察时长的 7 倍或晚于重置时不显示。\n曲线显示剩余量，卡片显示采样期间的消耗，可能小于实际用量。");
}

/// 横轴使用真实时间。断采、换周期、充值时分开画，指向曲线可以查看原始采样。
fn chart(c: &Card, u: &Usage, period: usize) {
    const LEFT: f32 = 46.;
    const RIGHT: f32 = 372.;
    const TOP: f32 = 108.;
    const BOTTOM: f32 = 136.;
    let start = u.starts[period];
    let data = &u.samples[u.samples.partition_point(|(at, _, _)| *at < start)..];
    let hit = c.hit(42., 105., 334., 43., "quota-analysis-chart");
    c.fill(42., 105., 334., 34., 6., Color32::from_white_alpha(10));
    if data.len() < 2 {
        c.centered_text(
            209.,
            122.,
            if data.is_empty() {
                "此时段暂无采样"
            } else {
                "仅有一次采样 · 等待下一次刷新"
            },
            10.,
            W::Regular,
            theme::GRAY,
            H::Center,
        );
        return;
    }
    let (low, high) = data.iter().fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(lo, hi), &(_, v, _)| (lo.min(v), hi.max(v)),
    );
    let from = data[0].0;
    let to = data.last().unwrap().0.max(from + 1);
    let xy = |at: i64, value: f64| {
        let x = LEFT + (RIGHT - LEFT) * ((at - from) as f64 / (to - from) as f64) as f32;
        let level = if high > low {
            ((value - low) / (high - low)) as f32
        } else {
            0.5
        };
        (x, BOTTOM - level * (BOTTOM - TOP))
    };
    for i in 1..4 {
        let x = LEFT + (RIGHT - LEFT) * i as f32 / 4.;
        c.seg((x, TOP), (x, BOTTOM), 0.7, Color32::from_white_alpha(22));
    }
    let mut previous: Option<(f32, f32)> = None;
    for (index, &(at, v, connected)) in data.iter().enumerate() {
        let p = xy(at, v);
        let ending = index + 1 == data.len() || !data[index + 1].2;
        if connected {
            if let Some(last) = previous {
                if !ending && p.0 - last.0 < 1. {
                    continue;
                }
                c.seg(last, p, 1.6, theme::SOFT_GREEN);
            }
        } else {
            c.circle(p.0, p.1, 1.8, theme::GRAY);
        }
        if ending {
            c.circle(p.0, p.1, 2.1, theme::SOFT_GREEN);
        }
        previous = Some(p);
    }
    c.centered_text(
        LEFT,
        144.,
        &local_time(from, period == 0),
        8.5,
        W::Regular,
        theme::DIM,
        H::Left,
    );
    c.centered_text(
        RIGHT,
        144.,
        &local_time(to, period == 0),
        8.5,
        W::Regular,
        theme::DIM,
        H::Right,
    );
    if let Some(cursor) = hit.hover_pos() {
        let i = data
            .partition_point(|&(t, v, _)| c.pos(xy(t, v).0, TOP).x < cursor.x)
            .min(data.len() - 1);
        let x = |n: usize| c.pos(xy(data[n].0, data[n].1).0, TOP).x;
        let i = if i > 0 && (x(i - 1) - cursor.x).abs() < (x(i) - cursor.x).abs() {
            i - 1
        } else {
            i
        };
        let (t, v, _) = data[i];
        let pos = xy(t, v);
        c.seg((pos.0, TOP), (pos.0, BOTTOM), 0.8, theme::GRAY);
        c.circle(pos.0, pos.1, 2.8, theme::WHITE);
        hit.on_hover_text(format!(
            "{} · 剩余 {}",
            local_time(t, false),
            number(v, u.metric.unit(), false)
        ));
    }
    let caption = if u.spent[period].is_none() {
        "缺少连续读数".into()
    } else {
        format!("{} · {} 次采样", SPANS[period], data.len())
    };
    c.centered_text(
        209.,
        144.,
        &caption,
        8.5,
        W::Regular,
        theme::GRAY,
        H::Center,
    );
}
