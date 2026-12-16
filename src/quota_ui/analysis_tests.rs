//! 合成样本直接进入既有无窗口测试上下文，不连接外部服务。
use super::*;
use crate::quota::{Account, Provider, Snapshot, Window};

fn labels(h: &H) -> Vec<String> {
    h.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect()
}

fn sample(at: i64, value: f32, reset: i64) -> Snapshot {
    Snapshot {
        at,
        windows: vec![Window {
            label: "5 小时".into(),
            seconds: Some(18000),
            remaining: value,
            reset: Some(reset),
            amount: None,
        }],
        ..Default::default()
    }
}

fn setup() -> H {
    let mut h = H::new();
    let now = chrono::Local::now().timestamp() - 10;
    h.app.quota.config.enabled = true;
    for (id, value) in [("开发", 70.), ("测试", 12.), ("备用", 42.)] {
        h.app.quota.config.accounts.push(Account {
            id: id.into(),
            provider: Provider::Codex,
            alias: id.into(),
            source: Default::default(),
            slot: None,
            enabled: true,
            pinned: false,
        });
        for i in 0..4 {
            h.app.quota_event(crate::quota::Event {
                id: id.into(),
                result: Ok(sample(
                    now - (3 - i) * 1800,
                    value + (3 - i) as f32 * 5.,
                    now + 14400,
                )),
            });
        }
    }
    h.app.quota.config.selected = "开发".into();
    h.app.show_page(6);
    h.hover(H::local(200., 80.), 1.);
    h
}

#[test]
fn analysis_opens_sorts_switches_accounts_and_returns_without_reordering_pins() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = setup();
    let before = h.app.quota.config.accounts.clone();
    h.click_text("用量分析");
    h.frame(vec![]);
    for label in ["今日", "本周", "本月", "本机采样", "‹ 返回概览"] {
        assert!(labels(&h).iter().any(|s| s == label), "缺少 {label}");
    }
    h.click_text("默认排序");
    h.frame(vec![]);
    let names = labels(&h)
        .into_iter()
        .filter(|s| ["开发", "测试", "备用"].contains(&s.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(names, ["测试", "备用", "开发"]);
    h.click_text("测试");
    h.frame(vec![]);
    assert_eq!(h.app.quota.config.selected, "测试");
    assert!(labels(&h).iter().any(|s| s.contains("剩余 12%")));
    assert!(labels(&h)
        .iter()
        .any(|s| s.contains("预计") && s.contains("耗尽")));
    for label in ["本月", "本周", "今日"] {
        h.click_text(label);
        h.frame(vec![]);
        let chart = h
            .ctx
            .read_response(egui::Id::new(("card", true, "quota-analysis-chart")))
            .unwrap();
        for arrow in ["nav-l", "nav-r"] {
            let other = h
                .ctx
                .read_response(egui::Id::new(("card", true, arrow)))
                .unwrap();
            assert!(!chart.rect.intersects(other.rect));
        }
    }
    assert_eq!(h.app.quota.config.accounts, before);
    h.click_text("‹ 返回概览");
    h.frame(vec![]);
    assert!(labels(&h).iter().any(|s| s == "用量分析"));
    assert_eq!(h.app.quota.config.selected, "测试");
}

#[test]
fn upcoming_reset_is_opt_in_and_deduplicated_per_account_and_window() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = setup();
    let now = chrono::Local::now().timestamp();
    h.app.quota_event(crate::quota::Event {
        id: "开发".into(),
        result: Ok(sample(now, 22., now + 900)),
    });
    let count = |h: &H| {
        h.app
            .history
            .iter()
            .filter(|alert| alert.title == "额度即将重置")
            .count()
    };
    h.app.quota_upcoming_resets(now);
    assert_eq!(count(&h), 0);
    h.app.settings.quota_reset_soon = true;
    h.app.quota_upcoming_resets(now);
    h.app.quota_upcoming_resets(now + 60);
    assert_eq!(count(&h), 1);
    h.app.settings.save();
    assert!(crate::model::Settings::load().quota_reset_soon);
}

#[test]
#[ignore = "合成额度快照的界面预览"]
fn usage_gallery() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = setup();
    h.click_text("用量分析");
    h.frame(vec![]);
    h.click_text("测试");
    h.frame(vec![]);
    h.click_text("本月");
    let dest = std::path::PathBuf::from(std::env::var_os("DAOZAI_FEATURE_PREVIEW_DIR").unwrap());
    std::fs::create_dir_all(&dest).unwrap();
    let mut raster = feature_raster();
    shoot_feature(
        &mut h,
        &mut raster,
        &dest,
        "usage",
        60,
        Some(H::local(205., 18.)),
        "2026-11-04",
    );
}

#[test]
fn analysis_empty_stale_and_expired_snapshots_never_display_a_false_forecast() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = setup();
    h.app.quota.rows.remove("开发");
    h.app.quota_history.accounts.remove("开发");
    h.click_text("用量分析");
    h.frame(vec![]);
    assert!(labels(&h).iter().any(|s| s == "暂无可用的额度记录"));
    h.click_text("测试");
    h.frame(vec![]);
    let count = h.app.quota_history.accounts["测试"].len();
    h.app.quota_event(crate::quota::Event {
        id: "测试".into(),
        result: Err("暂时离线".into()),
    });
    h.frame(vec![]);
    assert_eq!(h.app.quota_history.accounts["测试"].len(), count);
    assert!(labels(&h).iter().any(|s| s.contains("等待刷新后再预测")));
    let now = chrono::Local::now().timestamp();
    h.app.quota_event(crate::quota::Event {
        id: "测试".into(),
        result: Ok(sample(now, 10., now - 1)),
    });
    h.frame(vec![]);
    assert!(labels(&h).iter().any(|s| s.contains("已过重置时间")));
    assert!(!labels(&h).iter().any(|s| s.contains("预计")));
}
