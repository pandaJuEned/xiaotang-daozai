//! 额度消耗历史：每次额度刷新成功后记一笔，用于在岛上和 NOS 看「一天掉了多少」。
//!
//! 只存展示用的数值：账号 id、时间、余额文字、各窗口剩余百分比。
//! 按账号保留最近 `PER_ACCOUNT` 条，文件放在配置目录，跨设备同步时
//! 由 presence 带上最近若干点，NOS 落库汇总。
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// 每个账号保留的采样点；一天 8 次刷新约够看两周。
pub const PER_ACCOUNT: usize = 240;
/// presence 里每条最多带多少个点（8 KB 上限下取小值，约 1 天的量）。
pub const UPLOAD_POINTS: usize = 12;
/// 同一账号两次采样至少隔这么久，避免手动连续点刷新刷出一堆重复点。
const MIN_GAP_SECONDS: i64 = 60;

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
        let cutoff = chrono::Local::now().timestamp() - 90 * 24 * 3600;
        self.accounts.retain(|_, points| {
            points.retain(|point| point.at >= cutoff);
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
            let _ = std::fs::write(Self::path(), raw);
        }
    }

    /// 记一笔。与上一个点间隔太近、或数值完全没变时不重复记（保留心跳式稀疏采样）。
    pub fn record(&mut self, id: &str, point: Point) {
        let points = self.accounts.entry(id.to_string()).or_default();
        if let Some(last) = points.last() {
            let same = last.balance == point.balance
                && last.remaining == point.remaining
                && last.window == point.window;
            if same && point.at - last.at < MIN_GAP_SECONDS {
                return;
            }
            if point.at <= last.at {
                return;
            }
        }
        points.push(point);
        if points.len() > PER_ACCOUNT {
            let start = points.len() - PER_ACCOUNT;
            points.drain(..start);
        }
    }

    /// 某账号最近 `limit` 个点，升序。
    pub fn recent(&self, id: &str, limit: usize) -> &[Point] {
        let points = self.accounts.get(id).map(Vec::as_slice).unwrap_or(&[]);
        let start = points.len().saturating_sub(limit);
        &points[start..]
    }

    /// 24 小时内的消耗摘要：首末余额差与窗口掉幅，供岛上「日耗」一行。
    pub fn daily_change(&self, id: &str, now: i64) -> Option<(Option<f64>, Option<f32>)> {
        let points = self.accounts.get(id)?;
        let cutoff = now - 24 * 3600;
        let day: Vec<&Point> = points.iter().filter(|p| p.at >= cutoff).collect();
        if day.len() < 2 {
            return None;
        }
        let first = day.first()?;
        let last = day.last()?;
        let balance = match (parse_amount(&first.balance), parse_amount(&last.balance)) {
            (Some(a), Some(b)) if a > 0.0 || b > 0.0 => Some(b - a),
            _ => None,
        };
        let remaining = match (first.remaining, last.remaining) {
            (Some(a), Some(b)) => Some(b - a),
            _ => None,
        };
        (balance.is_some() || remaining.is_some()).then_some((balance, remaining))
    }
}

/// 从「3044 积分」「CNY 12.34」「¥ 8.5」里抠出数值。
pub fn parse_amount(text: &str) -> Option<f64> {
    let mut digits = String::new();
    let mut seen_dot = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if ch == '.' && !seen_dot && !digits.is_empty() {
            seen_dot = true;
            digits.push(ch);
        } else if !digits.is_empty() && (ch.is_whitespace() || ch == ',') {
            continue;
        } else if !digits.is_empty() {
            break;
        }
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(at: i64, balance: &str, remaining: f32) -> Point {
        Point { at, balance: balance.into(), remaining: Some(remaining), window: "5 小时".into() }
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
    }
}
