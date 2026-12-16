use super::*;
use crate::app::{CALENDAR_PAGE, TIME_ISLAND_PAGE, TODO_PAGE, WEATHER_PAGE};
use crate::{nos, nos_life, weather};

const DAY: &str = "2026-10-28";

fn fixture(day: &str) -> H {
    let mut h = H::new();
    let now = nos::wall_clock(day, "09:41").unwrap();
    let event = |uid: &str, kind: &str, title: &str, start: &str, end: &str, place: &str| {
        serde_json::from_value(serde_json::json!({
            "uid":uid,"kind":kind,"title":title,"date":day,"start_time":start,"end_time":end,"location":place
        })).unwrap()
    };
    h.app.settings.nos_enabled = true;
    h.app.set_nos_agenda(nos::Agenda {
        at: now,
        events: vec![
            event("a", "course", "信号与系统", "10:00", "11:40", "教三 402"),
            event("b", "break", "课间休息", "09:40", "10:00", ""),
            event("c", "meal", "午餐", "12:05", "12:35", "学生餐厅"),
            event("d", "workout", "羽毛球", "16:00", "17:00", "体育馆"),
            event(
                "e",
                "exam",
                "概率论随堂测验",
                "14:10",
                "15:00",
                "公教楼 101",
            ),
            event("f", "todo", "提交实验报告", "13:00", "", ""),
        ],
        ..Default::default()
    });
    h.app.set_nos_life(nos_life::Life {
        todos: vec![
            nos_life::Todo {
                title: "提交实验报告".into(),
                due_at: format!("{day}T13:00:00"),
                ..Default::default()
            },
            nos_life::Todo {
                title: "已做完的作业".into(),
                status: "finished".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    h.app.weather.snapshot = Some(weather::Snapshot {
        at: now,
        place: "厦门".into(),
        temp: 23.,
        code: 1,
        day: true,
        hourly: (0..12)
            .map(|i| weather::Hour {
                at: now - 41 * 60 + i * 3600,
                hour: 9 + i as u32,
                day: i < 9,
                temp: Some(23. + (i % 3) as f32),
                rain: Some(if i == 1 { 70 } else { 10 }),
                code: Some(if i == 1 { 61 } else { 1 }),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    });
    h.app.show_page(TIME_ISLAND_PAGE);
    h
}

fn has(h: &H, part: &str) -> bool {
    h.shapes
        .iter()
        .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains(part)))
}

fn button(h: &H, name: &str) -> Pos2 {
    h.ctx
        .read_response(egui::Id::new(("card", true, name)))
        .unwrap()
        .rect
        .center()
}

#[test]
fn nos_matter_from_two_feeds_is_counted_once_and_tracks_completion() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(DAY);
    let event = serde_json::from_value(serde_json::json!({
        "uid":"nos-matter-project", "kind":"matter", "title":"开题", "date":DAY,"all_day":true
    }))
    .unwrap();
    h.app.set_nos_agenda(nos::Agenda {
        events: vec![event],
        ..Default::default()
    });
    let mut life = nos_life::Life {
        matters: vec![nos_life::Matter {
            id: "project".into(),
            title: "开题".into(),
            due_date: DAY.into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    h.app.set_nos_life(life.clone());
    h.hover(H::local(110., 90.), 1.);
    assert!(has(&h, "安排 1") && has(&h, "开题"));
    life.matters[0].status = "finished".into();
    h.app.set_nos_life(life);
    h.frame(vec![]);
    assert!(has(&h, "安排 0") && !has(&h, "开题"));
}

#[test]
fn nos_course_weather_hint_and_plan_list_open_the_expected_task() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(DAY);
    h.hover(H::local(110., 90.), 1.);
    assert!(has(&h, "19 分钟后") && has(&h, "带伞") && has(&h, "教三 402"));
    assert!(has(&h, "信号与系统") && has(&h, "安排 5"));
    h.click(button(&h, "island-agenda"));
    h.frame(vec![]);
    for expected in ["课程", "午餐", "体育馆", "概率论随堂测验", "提交实验报告"]
    {
        assert!(has(&h, expected), "{expected}");
    }
    assert!(!has(&h, "课间休息") && !has(&h, "已做完"));
    h.click_text("提交实验报告");
    assert_eq!(h.app.page(), TODO_PAGE);
    assert_eq!(h.app.todo_view, 0);
    assert_eq!(h.app.nos_todos[0].text, "提交实验报告");
}

#[test]
fn time_island_drag_keeps_tracking_off_rail_and_demo_never_writes_data() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(DAY);
    h.hover(H::local(110., 90.), 1.);
    let start = H::local(45., 158.);
    let end = H::local(45. + 329. * 0.5, 75.);
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    h.hover(start, 0.1);
    h.frame(vec![pointer(start, true)]);
    h.cursor = Some(end);
    h.frame(vec![egui::Event::PointerMoved(end)]);
    assert!(h.app.time_island.dragging);
    h.frame(vec![pointer(end, false)]);
    h.frame(vec![]);
    assert_eq!(h.app.time_island.preview, nos::wall_clock(DAY, "15:30"));
    assert!(!h.app.time_island.dragging && has(&h, "羽毛球"));
    h.click(button(&h, "island-now"));
    h.frame(vec![]);
    assert!(h.app.time_island.preview.is_none() && has(&h, "09:41"));
    h.click(button(&h, "island-demo"));
    h.frame(vec![]);
    assert!(has(&h, "天气演示") && !has(&h, "信号与系统"));
    assert!(h.app.todos.items.is_empty());
    h.click(button(&h, "island-demo"));
    h.frame(vec![]);
    h.click(button(&h, "island-course"));
    assert_eq!(h.app.page(), CALENDAR_PAGE);
    assert_eq!(h.app.calendar.view.day.to_string(), DAY);
    assert!(h.app.calendar.view.focus.is_some());
}

#[test]
fn timeline_respects_disabled_modules_and_invalidates_after_nos_refresh() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(DAY);
    h.hover(H::local(110., 90.), 1.);
    h.app.set_nos_agenda(nos::Agenda::default());
    h.frame(vec![]);
    assert!(!has(&h, "教三 402") && has(&h, "提交实验报告"));
    h.app.settings.visible_pages[WEATHER_PAGE] = false;
    h.app.settings.visible_pages[TODO_PAGE] = false;
    h.frame(vec![]);
    assert!(has(&h, "天气已关闭") && has(&h, "安排 0"));
    assert!(!has(&h, "提交实验报告") && !has(&h, "厦门"));
}

#[test]
fn timeline_quarter_after_midnight_uses_next_day_weather_and_repeating_task() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(DAY);
    let mut recurring = crate::model::TodoItem::new("提交晨报");
    recurring.repeat = crate::model::REPEAT_ALL;
    recurring.done_on = Some(DAY.into());
    recurring.due = Some(format!("{DAY} 08:30"));
    h.app.todos.items.push(recurring);
    h.app.nos_agenda = None;
    h.app.nos_events.clear();
    h.app.nos_todos.clear();
    h.hover(H::local(110., 90.), 1.);
    assert!(has(&h, "明天 08:30") && has(&h, "提交晨报"));
    let last = nos::wall_clock(DAY, "21:00").unwrap();
    h.app
        .weather
        .snapshot
        .as_mut()
        .unwrap()
        .hourly
        .push(weather::Hour {
            at: last,
            hour: 21,
            day: false,
            temp: Some(17.),
            code: Some(0),
            ..Default::default()
        });
    h.click(H::local(374., 158.));
    h.frame(vec![]);
    assert!(has(&h, "21:30") && has(&h, "17°"));
    h.app.show_page(WEATHER_PAGE);
    h.frame(vec![]);
    assert!(h.app.time_island.preview.is_none());
}

#[test]
fn legacy_remote_pages_are_not_interpreted_as_time_island() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _h = H::new();
    let root = crate::model::config_dir();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("settings.txt"),
        "visible_pages=000000000001\npage_order=11,9,10,0,1,2,3,4,5,6,7,8\n",
    )
    .unwrap();
    let mut settings = crate::model::Settings::load();
    assert!(settings.visible_pages[10]);
    assert_eq!(settings.page_order[0], 9);
    assert_eq!(settings.time_position(), 11);
    settings.set_time_position(1);
    settings.visible_pages[11] = false;
    settings.save();
    let mut reloaded = crate::model::Settings::load();
    assert_eq!(reloaded.page_order, settings.page_order);
    assert_eq!(reloaded.visible_pages, settings.visible_pages);
    assert!(crate::sync_settings::set(
        &mut reloaded,
        "page_order",
        &serde_json::json!([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10])
    ));
    assert_eq!(reloaded.time_position(), 1);
    assert!(!crate::sync_settings::set(
        &mut reloaded,
        "time_island_position",
        &serde_json::json!(12)
    ));
}

#[test]
#[ignore = "生成不含用户数据的时光岛界面预览"]
fn timeline_gallery() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::path::PathBuf::from(std::env::var_os("DAOZAI_FEATURE_PREVIEW_DIR").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let day = "2026-11-04";
    let mut h = fixture(day);
    let mut raster = feature_raster();
    let cursor = Some(H::local(230., 90.));
    shoot_feature(&mut h, &mut raster, &dir, "timeline", 90, cursor, day);
    h.app.time_island.preview = nos::wall_clock(day, "10:15");
    shoot_feature(&mut h, &mut raster, &dir, "timeline-rain", 65, cursor, day);
    h.app.time_island.list_page = Some(0);
    shoot_feature(
        &mut h,
        &mut raster,
        &dir,
        "timeline-list",
        3,
        Some(H::local(230., 25.)),
        day,
    );
}
