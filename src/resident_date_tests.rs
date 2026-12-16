//! 无窗口验证常驻时间、日期、天气排序和日历注记。
use super::*;
use crate::bar_layout::{BATTERY, CLOCK, FOCUS, MUSIC, PET, QUOTA, WEATHER};
use crate::model::{Dock, ResidentDate, Settings};
use crate::side_dock::SideItem;
use chrono::NaiveDate;

fn text_bounds(h: &H, label: &str) -> Option<Rect> {
    h.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect()),
        _ => None,
    })
}

#[test]
fn settings_migrate_six_slots_and_keep_new_preferences() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _h = H::new();
    let path = crate::model::config_dir().join("settings.txt");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "resident_order=7,6,2,0,9,1\n").unwrap();
    let mut settings = Settings::load();
    assert!(settings.show_clock && settings.show_weather && !settings.clock_seconds);
    assert_eq!(settings.resident_date, ResidentDate::Off);
    assert_eq!(
        settings.resident_order,
        [FOCUS, MUSIC, QUOTA, CLOCK, WEATHER, PET, BATTERY]
    );
    settings.show_weather = false;
    settings.show_clock = false;
    settings.clock_seconds = true;
    settings.resident_date = ResidentDate::LunarOnly;
    settings.save();
    let saved = Settings::load();
    assert!(!saved.show_clock && !saved.show_weather && saved.clock_seconds);
    assert_eq!(saved.resident_date, ResidentDate::LunarOnly);
    assert_eq!(saved.resident_order, settings.resident_order);
    assert_eq!(saved.page_order, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    assert_eq!(saved.visible_pages, [true; crate::app::PAGE_COUNT]);
    for invalid in [
        "0,0,2,5,6,7,9",
        "0,1,2,5,6,7,99",
        "0,1,2",
        "0,1,2,no,6,7,9",
        "",
    ] {
        std::fs::write(
            &path,
            format!("resident_order={invalid}\nresident_date=invalid\n"),
        )
        .unwrap();
        let settings = Settings::load();
        assert!(settings.resident_order.is_empty());
        assert_eq!(settings.resident_date, ResidentDate::Off);
    }
}

#[test]
fn seconds_support_both_clock_formats_and_periods() {
    let mut settings = Settings::default();
    assert_eq!(settings.clock_text("23:59:58"), "23:59");
    settings.clock_seconds = true;
    for (input, expected) in [
        ("00:00:00", "00:00:00"),
        ("23:59:59", "23:59:59"),
        ("13:05", "13:05:00"),
        ("invalid", "--:--:--"),
    ] {
        assert_eq!(settings.clock_text(input), expected);
    }
    settings.clock_12h = true;
    settings.clock_period = 1;
    for (input, expected) in [
        ("00:00:01", "上午 12:00:01"),
        ("12:00:00", "下午 12:00:00"),
        ("13:05:08", "下午 1:05:08"),
    ] {
        assert_eq!(settings.clock_text(input), expected);
    }
    settings.clock_period = 2;
    assert_eq!(settings.clock_text("23:59:59"), "晚上 11:59:59");
}

#[test]
fn dates_and_clock_toggle_independently_in_the_collapsed_bar() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    h.app.settings.clock_seconds = true;
    h.app.settings.clock_period = 2;
    h.app.settings.resident_order = vec![WEATHER, CLOCK, QUOTA, PET, BATTERY, MUSIC, FOCUS];
    h.app.weather.snapshot = Some(crate::weather::Snapshot {
        temp: 19.0,
        ..Default::default()
    });
    h.power = (Some(76), false);
    h.quota_accounts(3);
    let day = NaiveDate::from_ymd_opt(2026, 10, 28).unwrap();
    let lunar = crate::lunar_calendar::for_date(day).unwrap().label;
    for mode in [
        ResidentDate::Gregorian,
        ResidentDate::LunarOnly,
        ResidentDate::Lunar,
        ResidentDate::Off,
    ] {
        h.app.settings.resident_date = mode;
        for show_clock in [true, false] {
            h.app.settings.show_clock = show_clock;
            for _ in 0..75 {
                h.frame(vec![]);
            }
            let clock = text_bounds(&h, "09:41:00");
            let gregorian = text_bounds(&h, "10月28日");
            let lunar_text = text_bounds(&h, &lunar);
            let weather = text_bounds(&h, "19°").unwrap();
            assert_eq!(clock.is_some(), show_clock);
            assert_eq!(
                gregorian.is_some(),
                matches!(mode, ResidentDate::Gregorian | ResidentDate::Lunar)
            );
            assert_eq!(
                lunar_text.is_some(),
                matches!(mode, ResidentDate::LunarOnly | ResidentDate::Lunar)
            );
            assert_eq!(
                h.app.resident.target.x[CLOCK].is_some(),
                show_clock || mode != ResidentDate::Off
            );
            if let (Some(clock), Some(date)) = (clock, gregorian.or(lunar_text)) {
                assert!(clock.right() < date.left());
            }
            if let (Some(date), Some(lunar)) = (gregorian, lunar_text) {
                assert!(date.bottom() < lunar.top());
            }
            if let Some(first) = clock.or(gregorian).or(lunar_text) {
                assert!(weather.right() < first.left());
            }
            h.app.settings.save();
            let saved = Settings::load();
            assert_eq!((saved.resident_date, saved.show_clock), (mode, show_clock));
        }
    }
    h.hover(Pos2::new(WIN_W / 2.0, 15.0), 1.0);
    assert!(
        text_bounds(&h, "09:41:00").is_some(),
        "关闭常驻时间后展开顶栏仍显示秒数"
    );
}

#[test]
fn side_dock_follows_resident_order_with_and_without_clock() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for dock in [Dock::Left, Dock::Right] {
        let mut h = H::new();
        h.app.settings.dock = dock;
        h.app.settings.clock_seconds = true;
        h.app.settings.resident_date = ResidentDate::Lunar;
        h.app.settings.resident_order = vec![WEATHER, BATTERY, CLOCK, QUOTA, MUSIC, FOCUS, PET];
        h.app.weather.snapshot = Some(crate::weather::Snapshot {
            temp: 19.0,
            ..Default::default()
        });
        for show in [true, false] {
            h.app.settings.show_clock = show;
            for _ in 0..75 {
                side_frame(&mut h, Some(Pos2::new(250.0, 580.0)));
            }
            let items = h.app.side_items();
            assert!(items.starts_with(&[SideItem::Weather, SideItem::Battery]));
            assert_eq!(items.contains(&SideItem::Clock), show);
            assert_eq!(items.last(), Some(&SideItem::Date(44.0)));
            assert_eq!(text_bounds(&h, "41").is_some(), show);
            assert_eq!(text_bounds(&h, "00").is_some(), show);
            assert!(text_bounds(&h, "11/4").is_some());
        }
    }
}

#[test]
fn calendar_lunar_annotation_follows_the_selected_day() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    let term = NaiveDate::from_ymd_opt(2026, 11, 22).unwrap();
    let previous = term.pred_opt().unwrap();
    h.app.select_calendar_day(term);
    h.app.open_calendar(None);
    h.hover(H::local(300.0, 40.0), 1.0);
    let label = text_bounds(&h, "农历十月十四").unwrap();
    assert!(label.right() < text_bounds(&h, "小雪").unwrap().left());
    assert!(label.bottom() < text_bounds(&h, "2026年11月").unwrap().top());
    let cell = h
        .ctx
        .read_response(egui::Id::new(("card", true, ("calendar-day", previous))))
        .unwrap();
    h.click(cell.interact_rect.center());
    h.frame(vec![]);
    assert_eq!(h.app.calendar.view.day, previous);
    assert!(text_bounds(&h, "农历十月十三").is_some());
    assert!(text_bounds(&h, "小雪").is_none());
}

#[test]
fn settings_controls_save_seconds_date_and_resident_switches() {
    fn draw(h: &mut H, events: Vec<egui::Event>) {
        h.t += 0.02;
        let time = h.t;
        let output = std::sync::Arc::new(Mutex::new(None));
        let capture = output.clone();
        egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let id = viewport.ids.this;
            let raw = egui::RawInput {
                time: Some(time),
                viewport_id: id,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(780.0, 1800.0))),
                events: events.clone(),
                viewports: std::iter::once((id, egui::ViewportInfo::default())).collect(),
                ..Default::default()
            };
            *capture.lock().unwrap() = Some(ctx.run(raw, |ctx| (viewport.viewport_ui_cb)(ctx)));
        });
        let _ = h
            .ctx
            .run(Default::default(), |ctx| h.app.settings_ui(ctx, false));
        h.shapes = output.lock().unwrap().take().unwrap().shapes;
    }
    fn click(h: &mut H, pos: Pos2) {
        for pressed in [true, false] {
            draw(
                h,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        draw(h, vec![]);
    }
    fn toggle(h: &mut H, label: &str) {
        let title = h
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label && t.pos.x > 190.0 => {
                    Some(t.visual_bounding_rect())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("找不到设置 {label}"));
        let switch = h
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Rect(r)
                    if (r.rect.size() - egui::vec2(34.0, 20.0)).length() < 0.1
                        && (r.rect.top() - title.top()).abs() < 18.0 =>
                {
                    Some(r.rect.center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("找不到 {label} 的开关"));
        click(h, switch);
    }
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.open_settings();
    h.ctx.set_embed_viewports(false);
    for _ in 0..3 {
        draw(&mut h, vec![]);
    }
    toggle(&mut h, "显示秒数");
    assert!(Settings::load().clock_seconds);
    for (label, mode) in [
        ("仅农历", ResidentDate::LunarOnly),
        ("仅公历", ResidentDate::Gregorian),
        ("公历＋农历", ResidentDate::Lunar),
    ] {
        let pos = text_bounds(&h, label).unwrap().center();
        click(&mut h, pos);
        assert_eq!(Settings::load().resident_date, mode);
    }
    h.app.settings_tab = 10;
    for _ in 0..3 {
        draw(&mut h, vec![]);
    }
    toggle(&mut h, "时间");
    toggle(&mut h, "天气");
    let saved = Settings::load();
    assert!(!saved.show_clock && !saved.show_weather);
    assert_eq!(saved.resident_date, ResidentDate::Lunar);
    assert!(saved.visible_pages[crate::app::WEATHER_PAGE]);
}
