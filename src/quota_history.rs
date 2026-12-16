//! 按账号记录展示数值。只统计同一单位、同一周期内实际观察到的下降。
use chrono::{Datelike, Local, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// 默认每 3 分钟查询一次。即使每次都有变化也能容纳 90 天。
pub const PER_ACCOUNT: usize = 90 * 24 * 20;
const RETENTION: i64 = 90 * 86400;
const MAX_GAP: i64 = 6 * 3600;
/// 保持原有的 presence 点数上限。
pub const UPLOAD_POINTS: usize = 12;
/// 数值不变时保留心跳，仍能区分静止和离线。
const MIN_GAP_SECONDS: i64 = 15 * 60;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Point {
    /// Unix 秒。
    pub at: i64,
    /// 余额文字（「3044 积分」「CNY 12.34」），没有余额的账号为空。
    #[serde(default)]
    pub balance: String,
    /// 主窗口剩余百分比，没有窗口时为空。
    #[serde(default)]
    pub remaining: Option<f32>,
    /// 主窗口标签（「5 小时」），用于给点标注。
    #[serde(default)]
    pub window: String,
    /// 主窗口下次重置的 Unix 秒，旧记录不补造重置时间。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<i64>,
    /// 只用于确有点数单位的周期窗口，保留 remaining 原有的百分比含义。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    /// 账号 id → 采样点（按时间升序）。
    #[serde(default)]
    pub accounts: HashMap<String, Vec<Point>>,
}

impl History {
    pub fn path() -> PathBuf {
        crate::model::config_dir().join("quota-history.json")
    }

    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_slice::<History>(&raw).ok())
            .map(Self::prune)
            .unwrap_or_default()
    }

    /// 丢掉过老的点和空账号，避免文件无限长。
    fn prune(mut self) -> Self {
        let now = Local::now().timestamp();
        self.accounts.retain(|_, points| {
            points.retain(|point| (now - RETENTION..=now).contains(&point.at));
            points.sort_by_key(|point| point.at);
            points.dedup_by_key(|point| point.at);
            !points.is_empty()
        });
        for points in self.accounts.values_mut() {
            if points.len() > PER_ACCOUNT {
                let start = points.len() - PER_ACCOUNT;
                points.drain(..start);
            }
        }
        self
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(crate::model::config_dir());
        if let Ok(raw) = serde_json::to_vec(&self) {
            let _ = crate::model::atomic_write(&Self::path(), &raw);
        }
    }

    /// 记一笔。与上一个点间隔太近、或数值完全没变时不重复记（保留心跳式稀疏采样）。
    pub fn record(&mut self, id: &str, point: Point) -> bool {
        if point.at <= 0 || point.at > Local::now().timestamp() || id.is_empty() {
            return false;
        }
        let points = self.accounts.entry(id.to_string()).or_default();
        if let Some(last) = points.last() {
            let same = last.balance == point.balance
                && last.remaining == point.remaining
                && last.window == point.window
                && last.reset == point.reset
                && last.seconds == point.seconds
                && last.points == point.points;
            if point.at <= last.at || (same && point.at - last.at < MIN_GAP_SECONDS) {
                return false;
            }
        }
        let cutoff = point.at - RETENTION;
        points.push(point);
        let expired = points.partition_point(|p| p.at < cutoff);
        points.drain(..expired.max(points.len().saturating_sub(PER_ACCOUNT)));
        true
    }

    /// 某账号最近 `limit` 个点，升序。
    pub fn recent(&self, id: &str, limit: usize) -> &[Point] {
        let points = self.accounts.get(id).map(Vec::as_slice).unwrap_or(&[]);
        let start = points.len().saturating_sub(limit);
        &points[start..]
    }

    /// 兼容旧调用的 24 小时下降量。回充不抵消已经观察到的使用量。
    pub fn daily_change(&self, id: &str, now: i64) -> Option<(Option<f64>, Option<f32>)> {
        let points = self.accounts.get(id)?;
        let day = &points[points.partition_point(|p| p.at < now.saturating_sub(86400))
            ..points.partition_point(|p| p.at <= now)];
        let last = day.last()?;
        let change = |key: Metric| {
            let mut delta = None;
            for pair in day.windows(2) {
                if let Some(drop) = key.drop_between(&pair[0], &pair[1]) {
                    *delta.get_or_insert(0.0) -= drop;
                }
            }
            delta
        };
        let balance = amount(&last.balance).and_then(|(_, unit)| change(Metric::Balance(unit)));
        let remaining = change(last.window_metric(false)).map(|v| v as f32);
        (balance.is_some() || remaining.is_some()).then_some((balance, remaining))
    }
}

/// 没有币种的站点配额只在本账号内比较，不隐式换算成货币。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Metric {
    Balance(&'static str),
    Window {
        label: String,
        seconds: Option<i64>,
        points: bool,
    },
}

impl Point {
    fn window_metric(&self, points: bool) -> Metric {
        Metric::Window {
            label: self.window.clone(),
            seconds: self.seconds,
            points,
        }
    }

    pub(crate) fn metric(&self) -> Option<Metric> {
        if let Some((_, unit)) = amount(&self.balance) {
            return Some(Metric::Balance(unit));
        }
        let key = self.window_metric(self.points.is_some());
        key.value(self).map(|_| key)
    }
}

impl Metric {
    pub(crate) fn unit(&self) -> &'static str {
        match self {
            Self::Balance(unit) => unit,
            Self::Window { points: true, .. } => "点",
            Self::Window { .. } => "%",
        }
    }

    pub(crate) fn value(&self, p: &Point) -> Option<f64> {
        match self {
            Self::Balance(unit) => amount(&p.balance)
                .filter(|(_, u)| u == unit)
                .map(|(v, _)| v),
            Self::Window {
                label,
                seconds,
                points,
            } => {
                if p.window != *label
                    || label.is_empty()
                    || matches!((p.seconds,seconds),(Some(a),Some(b)) if a!=*b)
                {
                    return None;
                }
                if *points {
                    p.points.filter(|v| v.is_finite() && *v >= 0.)
                } else {
                    p.remaining
                        .map(f64::from)
                        .filter(|v| (0.0..=100.0).contains(v))
                }
            }
        }
    }

    fn drop_between(&self, a: &Point, b: &Point) -> Option<f64> {
        let gap = b.at.checked_sub(a.at)?;
        if !(1..=MAX_GAP).contains(&gap)
            || a.reset.is_some_and(|t| t <= b.at)
            || b.reset.is_some_and(|t| t <= b.at)
        {
            return None;
        }
        if let Self::Window { seconds, .. } = self {
            if seconds
                .or(a.seconds)
                .or(b.seconds)
                .is_some_and(|s| s > 0 && gap >= s)
            {
                return None;
            }
            if matches!((a.seconds,b.seconds),(Some(x),Some(y)) if x!=y) {
                return None;
            }
            if let (Some(old), Some(next)) = (a.reset, b.reset) {
                // 部分服务返回剩余秒数，换算绝对时刻有少量偏差。
                if old.abs_diff(next) > 120 {
                    return None;
                }
            }
        }
        let drop = self.value(a)? - self.value(b)?;
        (drop >= 0.0 && drop.is_finite()).then_some(drop)
    }
}

/// 兼容早期余额中带币种和紧凑后缀的数字。拒绝拼接标签、百分比或两个金额。
fn amount(text: &str) -> Option<(f64, &'static str)> {
    let mut raw = text.trim();
    let mut unit = "";
    for (token, canonical) in [
        ("CNY", "元"),
        ("RMB", "元"),
        ("USD", "USD"),
        ("¥", "元"),
        ("￥", "元"),
        ("$", "USD"),
        ("元", "元"),
        ("积分", "积分"),
        ("点", "点"),
        ("站点配额", "站点配额"),
        ("站点单位", "站点单位"),
    ] {
        if let Some(rest) = raw.strip_prefix(token).or_else(|| raw.strip_suffix(token)) {
            if !unit.is_empty() && unit != canonical {
                return None;
            }
            unit = canonical;
            raw = rest.trim();
        }
    }
    let scale = match raw.chars().last()? {
        'k' | 'K' => 1000.,
        '万' => 10000.,
        '亿' => 100_000_000.,
        _ => 1.,
    };
    if scale != 1. {
        raw = raw.strip_suffix(raw.chars().last()?)?.trim();
    }
    let value = if raw.contains(',') {
        let mut chunks = raw
            .trim_start_matches(['+', '-'])
            .split('.')
            .next()?
            .split(',');
        if !(1..=3).contains(&chunks.next()?.len())
            || chunks.any(|part| part.len() != 3)
            || raw
                .split_once('.')
                .is_some_and(|(_, decimals)| decimals.contains(','))
        {
            return None;
        }
        raw.replace(',', "").parse::<f64>().ok()?
    } else {
        raw.parse::<f64>().ok()?
    } * scale;
    value.is_finite().then_some((value, unit))
}

pub fn parse_amount(text: &str) -> Option<f64> {
    amount(text).map(|(value, _)| value)
}

#[derive(Debug)]
pub(crate) struct Usage {
    pub metric: Metric,
    pub current: f64,
    pub at: i64,
    pub reset: Option<i64>,
    pub starts: [i64; 3],
    pub spent: [Option<f64>; 3],
    /// 同一时间轴的剩余量。断点不画线，避免暗示跨补充或离线的连续变化。
    pub samples: Vec<(i64, f64, bool)>,
    pub forecast: Option<i64>,
}

fn period_starts(now: i64) -> Option<[i64; 3]> {
    let day = Local.timestamp_opt(now, 0).single()?.date_naive();
    let week = day.checked_sub_days(chrono::Days::new(
        day.weekday().num_days_from_monday() as u64
    ))?;
    let start = |date: chrono::NaiveDate| {
        // 少数时区的夏令时从午夜开始，取当天第一个存在的本地时刻。
        (0..=180).find_map(|minutes| {
            Local
                .from_local_datetime(&date.and_hms_opt(minutes / 60, minutes % 60, 0)?)
                .earliest()
                .map(|t| t.timestamp())
        })
    };
    Some([start(day)?, start(week)?, start(day.with_day(1)?)?])
}

/// 只外推最近连续一段，至少 4 次采样、三次下降、覆盖一小时。
/// 时间以最后一次实际读数为基准，不能越过重置时刻或把已过期的预测当成实时值。
fn predict(samples: &[(i64, f64, bool)], now: i64, reset: Option<i64>) -> Option<i64> {
    let &(at, current, _) = samples.last()?;
    if current <= 0. || now - at > 3600 {
        return None;
    }
    let mut first = samples.len() - 1;
    let mut drops = 0;
    while first > 0 && samples[first].2 && samples[first - 1].0 >= at - 86400 {
        drops += usize::from(samples[first - 1].1 > samples[first].1);
        first -= 1;
    }
    let elapsed = at - samples[first].0;
    if samples.len() - first < 4 || drops < 3 || elapsed < 3600 {
        return None;
    }
    let eta = (current / (samples[first].1 - current) * elapsed as f64).ceil();
    if !eta.is_finite() || eta > elapsed as f64 * 7. {
        return None;
    }
    let end = at.checked_add(eta as i64)?;
    (end > now && reset.is_none_or(|r| end < r)).then_some(end)
}

#[derive(Clone, Copy, Default)]
pub(crate) enum Renewal {
    #[default]
    Unknown,
    XmuWeek,
    WorkBuddyMonth,
}
impl Renewal {
    /// 有明确发放规则但接口未返回精确重置秒数。跨发放日期时不推算消耗。
    fn crosses(self, before: i64, after: i64) -> bool {
        if matches!(self, Self::Unknown) {
            return false;
        }
        let Some(a) = chrono::DateTime::from_timestamp(before, 0) else {
            return true;
        };
        let Some(b) = chrono::DateTime::from_timestamp(after, 0) else {
            return true;
        };
        let zone = chrono_tz::Asia::Shanghai;
        let (a, b) = (a.with_timezone(&zone), b.with_timezone(&zone));
        match self {
            Self::XmuWeek => a.iso_week() != b.iso_week(),
            Self::WorkBuddyMonth => (a.year(), a.month()) != (b.year(), b.month()),
            Self::Unknown => false,
        }
    }
}

pub(crate) fn analyze(
    history: &[Point],
    current: Option<&Point>,
    now: i64,
    renewal: Renewal,
) -> Option<Usage> {
    let starts = period_starts(now)?;
    let oldest = starts[1].min(starts[2]).min(now - 86400);
    let history = &history
        [history.partition_point(|p| p.at < oldest)..history.partition_point(|p| p.at <= now)];
    let current = current
        .filter(|p| p.at > 0 && p.at <= now && history.last().is_none_or(|last| p.at >= last.at));
    let last = current.or_else(|| history.last())?;
    let metric = last.metric()?;
    let mut spent = [None; 3];
    let mut samples = Vec::new();
    let mut previous = None;
    for point in history
        .iter()
        .filter(|p| current.is_none_or(|c| c.at != p.at))
        .chain(current)
    {
        let drop = previous
            .filter(|p: &&Point| !renewal.crosses(p.at, point.at))
            .and_then(|p| metric.drop_between(p, point));
        if let (Some(p), Some(delta)) = (previous, drop) {
            for (i, &start) in starts.iter().enumerate() {
                if p.at >= start {
                    *spent[i].get_or_insert(0.) += delta;
                }
            }
        }
        if let Some(value) = metric.value(point) {
            samples.push((point.at, value, drop.is_some()));
        }
        previous = Some(point);
    }
    let forecast = predict(&samples, now, last.reset).filter(|end| !renewal.crosses(last.at, *end));
    Some(Usage {
        current: metric.value(last)?,
        metric,
        at: last.at,
        reset: last.reset,
        starts,
        spent,
        samples,
        forecast,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(at: i64, balance: &str, remaining: f32) -> Point {
        Point {
            at,
            balance: balance.into(),
            remaining: Some(remaining),
            window: "5 小时".into(),
            ..Default::default()
        }
    }

    #[test]
    fn records_and_dedups_close_points() {
        let mut history = History::default();
        history.record("a", point(1000, "100", 80.0));
        history.record("a", point(1010, "100", 80.0)); // 10 秒后同样数值：跳过
        history.record("a", point(1020, "90", 70.0)); // 数值变了：记录
        assert_eq!(history.recent("a", 10).len(), 2);
    }

    #[test]
    fn recent_keeps_only_the_tail() {
        let mut history = History::default();
        for i in 0..PER_ACCOUNT + 30 {
            history.record("a", point(1000 + i as i64 * 120, "100", 90.0));
        }
        assert_eq!(history.recent("a", 5).len(), 5);
        assert!(history.accounts["a"].len() <= PER_ACCOUNT);
    }

    #[test]
    fn daily_change_compares_first_and_last_of_24h() {
        let mut history = History::default();
        let now = 100_000;
        history.record("a", point(now - 30 * 3600, "500", 90.0)); // 超过 24h，不参与
        history.record("a", point(now - 3600, "400", 80.0));
        history.record("a", point(now, "300", 70.0));
        let (balance, remaining) = history.daily_change("a", now).unwrap();
        assert_eq!(balance, Some(-100.0));
        assert!((remaining.unwrap() + 10.0).abs() < 0.01);
    }

    #[test]
    fn parses_common_balance_texts() {
        assert_eq!(parse_amount("3044 积分"), Some(3044.0));
        assert_eq!(parse_amount("CNY 12.34"), Some(12.34));
        assert_eq!(parse_amount("¥ 8.5"), Some(8.5));
        assert_eq!(parse_amount(""), None);
        assert_eq!(amount("CNY ¥3.04k"), Some((3040., "元")));
        assert_eq!(amount("1.2万 积分"), Some((12000., "积分")));
        assert_eq!(amount("USD $-1,200.25"), Some((-1200.25, "USD")));
        for invalid in [
            "10,20",
            "1,2.5",
            "5 小时剩余 42%",
            "CNY $12",
            "NaN",
            "inf",
            "额度暂不可查询",
        ] {
            assert_eq!(parse_amount(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn old_json_is_compatible_and_precision_is_not_lost() {
        let old:History=serde_json::from_str(r#"{"accounts":{"a":[{"at":1000,"balance":"CNY ¥1.2k","remaining":16,"window":"5 小时"}]}}"#).unwrap();
        let p = &old.accounts["a"][0];
        assert_eq!(p.reset, None);
        assert_eq!(p.metric().unwrap().value(p), Some(1200.));
        let sample = Point {
            reset: Some(2000),
            seconds: Some(18000),
            points: Some(2.375),
            ..p.clone()
        };
        assert_eq!(
            serde_json::from_slice::<Point>(&serde_json::to_vec(&sample).unwrap()).unwrap(),
            sample
        );
    }

    #[test]
    fn units_missing_samples_and_long_gaps_do_not_create_spending() {
        let now = Local
            .with_ymd_and_hms(2024, 5, 8, 18, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let samples = [
            point(now - 36000, "CNY 90", 90.),
            point(now - 7200, "CNY 60", 80.),
            point(now - 6000, "USD 25", 70.),
            point(now - 5700, "CNY 20", 60.),
            Point {
                at: now - 4500,
                ..Default::default()
            },
            point(now - 3600, "8 元", 50.),
            point(now - 1800, "6 元", 40.),
            point(now - 900, "12 元", 45.),
            point(now, "9 元", 30.),
        ];
        let data = analyze(&samples, None, now, Renewal::Unknown).unwrap();
        assert_eq!(data.spent, [Some(5.); 3]);
        assert_eq!(data.forecast, None);
        assert_eq!(data.samples.iter().filter(|p| p.2).count(), 2);
        let one = analyze(&samples[..2], None, now, Renewal::Unknown).unwrap();
        assert_eq!(one.spent, [None; 3]);
        assert!(analyze(&samples[..5], None, now, Renewal::Unknown).is_none());
    }

    #[test]
    fn local_midnight_monday_and_month_start_use_complete_intervals_only() {
        // 周三、月初、周一各跨一次边界。跨界差值不分摊给任意一侧。
        for (month, day, today, week, monthly) in [
            (5, 8, 2., 6., 6.),
            (5, 1, 2., 6., 2.),
            (5, 6, 2., 2., 6.),
            (1, 1, 2., 2., 2.),
        ] {
            let now = Local
                .with_ymd_and_hms(2024, month, day, 1, 0, 0)
                .single()
                .unwrap()
                .timestamp();
            let samples = [
                point(now - 7200, "", 80.),
                point(now - 5400, "", 79.),
                point(now - 3600, "", 76.),
                point(now, "", 74.),
                point(now + 30, "", 1.),
            ];
            let data = analyze(&samples, None, now, Renewal::Unknown).unwrap();
            assert_eq!(data.spent, [Some(today), Some(week), Some(monthly)]);
            assert_eq!(data.current, 74.);
        }
    }

    #[test]
    fn forecast_needs_recent_continuous_depletion_and_must_precede_reset() {
        let now = Local
            .with_ymd_and_hms(2024, 5, 8, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let mut samples = [
            point(now - 5400, "", 40.),
            point(now - 3600, "", 30.),
            point(now - 1800, "", 20.),
            point(now, "", 10.),
        ];
        let estimate = |s: &[Point], t| analyze(s, None, t, Renewal::Unknown).unwrap().forecast;
        assert_eq!(estimate(&samples, now), Some(now + 1800));
        assert_eq!(estimate(&samples[..3], now), None);
        assert_eq!(estimate(&samples, now + 3601), None);
        samples[3].reset = Some(now + 900);
        assert_eq!(estimate(&samples, now), None);
        samples[2].reset = Some(now);
        let data = analyze(&samples, None, now, Renewal::Unknown).unwrap();
        assert_eq!(data.spent[0], Some(20.));
        samples[1].window = "本周".into();
        assert_eq!(
            analyze(&samples, None, now, Renewal::Unknown)
                .unwrap()
                .spent[0],
            None
        );
    }

    #[test]
    fn renewal_and_points_are_not_interpreted_as_percentage_changes() {
        let stamp = chrono_tz::Asia::Shanghai
            .with_ymd_and_hms(2024, 4, 1, 0, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        assert!(Renewal::XmuWeek.crosses(stamp - 1, stamp));
        assert!(Renewal::WorkBuddyMonth.crosses(stamp - 1, stamp));
        let mut a = point(stamp, "", 90.);
        a.points = Some(120.5);
        let mut b = point(stamp + 100, "", 70.);
        b.points = Some(90.5);
        assert_eq!(b.metric().unwrap().drop_between(&a, &b), Some(30.));
        a.points = None;
        assert_eq!(b.metric().unwrap().drop_between(&a, &b), None);
    }
}
