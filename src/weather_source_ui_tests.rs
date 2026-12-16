//! 和风设置的原生交互测试，仅使用占位凭据和合成天气。
use super::*;
use crate::{settings_theme::SettingsTheme, weather_source_ui::Provider};

fn fixture(theme: SettingsTheme) -> H {
    let mut h = H::new();
    h.app.settings.settings_theme = theme;
    h.app.settings_tab = 12;
    h.app.open_settings();
    h.ctx.set_embed_viewports(false);
    h.app.weather.snapshot = Some(crate::weather::Snapshot {
        place: "杭州".into(),
        temp: 19.0,
        code: 2,
        day: true,
        feels: Some(18.0),
        humidity: Some(58),
        wind: Some(12.0),
        high: Some(23.0),
        low: Some(15.0),
        at: chrono::Utc::now().timestamp(),
        ..Default::default()
    });
    h
}

#[test]
fn weather_badge_only_dims_after_repeated_failures_and_old_data() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for (provider, interval) in
        [(Provider::Qweather, crate::qweather::CURRENT_INTERVAL), (Provider::OpenMeteo, crate::weather::INTERVAL)]
    {
        let mut h = H::new();
        h.app.weather_source.displayed = provider;
        for (age, failures, gray) in [
            (interval + 900, 0, false),
            (interval * 3, 0, false),
            (interval * 3, 1, false),
            (interval, 2, false),
            (interval * 3, 2, true),
            (interval * 3, 0, false),
        ] {
            if provider == Provider::Qweather && failures > 0 {
                continue;
            }
            h.app.weather.failures = failures;
            let snapshot = crate::weather::Snapshot {
                place: "广州".into(),
                temp: 23.0,
                code: 2,
                day: true,
                at: chrono::Utc::now().timestamp() - age,
                ..Default::default()
            };
            let output = h.ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let c = crate::paint::Card::new(ui, Pos2::ZERO, ui.max_rect());
                    let layout = crate::bar_layout::Layout::new(false, 0, false, false, false, false, true);
                    h.app.paint_pill_weather(&c, 100.0, &layout, &snapshot);
                    h.app.paint_side_weather(&c, 220.0, 30.0, &snapshot);
                });
            });
            let colors: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "23°" => Some(t.fallback_color),
                    _ => None,
                })
                .collect();
            assert_eq!(colors.len(), 2, "横向和侧边都应显示温度");
            assert!(
                colors.iter().all(|c| *c == if gray { crate::theme::GRAY } else { crate::theme::WHITE }),
                "等待刷新或单次失败时应保持白色，只有连续失败且数据明显过期才变灰：age={age}, failures={failures}"
            );
        }
    }
}

// 通过真实的和风解析与缓存入口准备示例，避免逐帧轮询覆盖手工注入的天气。
fn qweather_data_fixture(h: &mut H) {
    let location = crate::qweather::Location {
        position: crate::weather::Position {
            lat: 30.27,
            lon: 120.15,
            label: "杭州".into(),
            region: "浙江省 · 杭州市".into(),
        },
        timezone: "Asia/Shanghai".into(),
    };
    let today = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Shanghai).date_naive();
    let now = chrono::Utc::now().timestamp();
    let days:Vec<_>=(0..7).map(|i|{let date=today+chrono::Duration::days(i);serde_json::json!({"forecastStartTime":format!("{date}T00:00+08:00"),"astro":{"sunrise":format!("{date}T06:23+08:00"),"sunset":format!("{date}T17:05+08:00")},"temperatureMax":{"value":23-i,"unit":"°C"},"temperatureMin":{"value":15-i/2,"unit":"°C"},"daytime":{"condition":{"code":"101"},"precipitation":{"probability":0.2}},"nighttime":{"precipitation":{"probability":0.3}}})}).collect();
    let credit = serde_json::json!({"attributions":["https://developer.qweather.com/attribution.html"]});
    let cache = serde_json::json!({"host":"example.re.qweatherapi.com","location":location,"current_at":now,"daily_at":now,"current":{"validTime":chrono::Utc::now().to_rfc3339(),"temperature":{"value":19,"unit":"°C"},"feelsLike":{"value":18,"unit":"°C"},"condition":{"code":"101","text":"多云"},"humidity":0.58,"wind":{"speed":{"value":3.333333,"unit":"m/s"}},"metadata":credit},"daily":{"days":days,"metadata":credit}});
    let dir = crate::model::config_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("qweather-cache.json"), serde_json::to_vec(&cache).unwrap()).unwrap();
    let source = &mut h.app.weather_source;
    source.displayed = Provider::Qweather;
    source.selected = Provider::Qweather;
    source.config.host = "example.re.qweatherapi.com".into();
    source.config.location = Some(location.clone());
    source.config.saved = vec![location.clone()];
    source.host = source.config.host.clone();
    source.picked = Some(location.clone());
    source.client = Some(
        crate::qweather::Client::new(
            &source.config.host,
            "fake-test-key",
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        )
        .unwrap(),
    );
    source.runtime.reset(&source.config.host, Some(location));
    h.app.weather.snapshot = source.runtime.snapshot();
}

fn draw(
    h: &mut H,
    events: Vec<egui::Event>,
    size: Vec2,
    scale: f32,
) -> (egui::FullOutput, Vec<(egui::ViewportId, egui::FullOutput)>) {
    let children = std::sync::Arc::new(Mutex::new(Vec::new()));
    let capture = children.clone();
    h.t += 0.02;
    let time = h.t;
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        let id = viewport.ids.this;
        let raw = egui::RawInput {
            viewport_id: id,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(time),
            events: events.clone(),
            viewports: std::iter::once((
                id,
                egui::ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() },
            ))
            .collect(),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| (viewport.viewport_ui_cb)(ctx));
        capture.lock().unwrap().push((id, out));
    });
    let root =
        h.ctx.run(egui::RawInput { time: Some(time), ..Default::default() }, |ctx| h.app.settings_ui(ctx, false));
    let child_frames = std::mem::take(&mut *children.lock().unwrap());
    h.shapes = child_frames
        .iter()
        .find(|(id, _)| *id == egui::ViewportId::from_hash_of("daozai-settings"))
        .unwrap()
        .1
        .shapes
        .clone();
    (root, child_frames)
}

fn click(h: &mut H, label: &str) {
    let point = h
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("未找到控件：{label}"));
    for pressed in [true, false] {
        draw(
            h,
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
            egui::vec2(740.0, 980.0),
            1.0,
        );
    }
}

#[test]
fn qweather_verified_connection_is_prominent_and_cities_have_dropdown_controls() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(SettingsTheme::Dark);
    h.app.weather_source.selected = Provider::Qweather;
    h.app.weather_source.mock_verified();
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    let texts: Vec<_> = h
        .shapes
        .iter()
        .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text()) } else { None })
        .collect();
    assert!(texts.contains(&"连接测试通过"), "成功状态应明确显示在配置区");
    assert!(texts.contains(&"不限省份"), "省份应有可直接选择的下拉列表");
    assert!(texts.contains(&"添加城市"), "保存城市应有独立入口");
}

fn district(name: &str, index: usize) -> crate::qweather::Location {
    crate::qweather::Location {
        position: crate::weather::Position {
            lat: 30.42 + index as f64 * 0.01,
            lon: 119.99,
            label: name.into(),
            region: "浙江省 · 杭州市".into(),
        },
        timezone: "Asia/Shanghai".into(),
    }
}

#[test]
fn qweather_five_saved_cities_are_independent_selectable_and_removable() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(SettingsTheme::Dark);
    h.app.weather_source.selected = Provider::Qweather;
    h.app.weather_source.mock_verified();
    h.app.settings.weather_saved = vec![district("默认来源城市", 0).position];
    let original = h.app.settings.weather_saved.clone();
    let locations: Vec<_> =
        ["余杭", "临平", "富阳", "临安", "桐庐"].iter().enumerate().map(|(i, n)| district(n, i)).collect();
    for location in &locations {
        h.app.weather_source.mock_choose_city(location.clone());
        h.app.qweather_add_city();
    }
    assert_eq!(h.app.weather_source.config.saved.len(), 5);
    assert!(h.app.weather_source.displayed == Provider::OpenMeteo, "添加城市不能自动切换来源");
    h.app.weather_source.mock_choose_city(locations[0].clone());
    h.app.qweather_add_city();
    assert_eq!(h.app.weather_source.config.saved.len(), 5, "同一城市不能重复保存");
    h.app.weather_source.mock_choose_city(district("建德", 6));
    h.app.qweather_add_city();
    assert_eq!(h.app.weather_source.config.saved.len(), 5, "第六个城市不能绕过上限");
    assert_eq!(h.app.settings.weather_saved, original);
    assert_eq!(crate::qweather::Config::load().saved.len(), 5);
    h.app.weather_source.mock_choose_city(locations[0].clone());
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    click(&mut h, "保存并启用");
    assert!(h.app.weather_source.displayed == Provider::Qweather);
    h.app.qweather_select_location(locations[3].clone());
    assert!(h.app.weather_source.config.location.as_ref() == Some(&locations[3]));
    h.app.qweather_remove_city(&locations[1]);
    assert!(h.app.weather_source.config.location.as_ref() == Some(&locations[3]));
    h.app.qweather_remove_city(&locations[3]);
    assert!(h.app.weather_source.config.location.as_ref() == Some(&locations[0]), "删除当前城市后应切换到剩余城市");
    for location in h.app.weather_source.config.saved.clone() {
        h.app.qweather_remove_city(&location);
    }
    assert!(h.app.weather_source.config.saved.is_empty() && h.app.weather_source.config.location.is_none());
    h.app.weather_tick();
    assert!(h.app.weather.snapshot.is_none());
    assert!(h.app.weather.error.as_ref().unwrap().contains("先选择"));
    h.app.weather_source.mock_choose_city(locations[0].clone());
    h.app.qweather_add_city();
    assert!(
        h.app.weather_source.config.location.is_none() && h.app.weather_source.picked.is_none(),
        "添加城市不能冒充已经切换到该城市"
    );
    h.app.qweather_select_location(locations[0].clone());
    assert!(h.app.weather_source.config.location.as_ref() == Some(&locations[0]));
    assert_eq!(h.app.settings.weather_saved, original);
}

#[test]
fn qweather_city_dropdown_supports_fuzzy_input_keyboard_selection_and_add() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(SettingsTheme::Dark);
    h.app.weather_source.selected = Provider::Qweather;
    h.app.weather_source.mock_verified();
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    click(&mut h, "不限省份");
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    let point = h
        .shapes
        .iter()
        .find_map(|s| {
            if let egui::Shape::Text(t) = &s.shape {
                (t.galley.text() == "北京").then(|| t.visual_bounding_rect().center())
            } else {
                None
            }
        })
        .expect("省份下拉应显示候选");
    for frame in 0..25 {
        let mut events = vec![egui::Event::PointerMoved(point)];
        if frame == 0 {
            events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -120.0),
                modifiers: Default::default(),
            });
        }
        draw(&mut h, events, egui::vec2(740.0, 980.0), 1.0);
    }
    click(&mut h, "浙江");
    assert_eq!(h.app.weather_source.province, "浙江");
    click(&mut h, "输入城市、县或区名称");
    draw(&mut h, vec![egui::Event::Text("杭".into())], egui::vec2(740.0, 980.0), 1.0);
    for _ in 0..26 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    let candidates = vec![district("杭州", 0), district("余杭", 1), district("临平", 2)];
    h.app.weather_source.mock_search_results(candidates.clone());
    for _ in 0..2 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    assert!(h.ctx.memory(|m| m.is_popup_open(egui::Id::new("qweather-city-options"))));
    assert!(
        h.shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t)if t.galley.text()=="杭州")),
        "模糊输入应显示匹配候选"
    );
    let key =
        |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
    draw(&mut h, vec![key(egui::Key::ArrowDown)], egui::vec2(740.0, 980.0), 1.0);
    draw(&mut h, vec![key(egui::Key::Enter)], egui::vec2(740.0, 980.0), 1.0);
    assert_eq!(h.app.weather_source.query, "余杭");
    draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    click(&mut h, "添加城市");
    assert!(h.app.weather_source.config.saved.contains(&candidates[1]));
    assert!(
        h.shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t)if t.galley.text()=="连接测试通过")),
        "搜索和添加不能覆盖连接成功状态"
    );
}

#[test]
fn qweather_draft_hides_default_cities_requires_validation_and_can_collapse_without_hiding_cities() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for theme in [SettingsTheme::Dark, SettingsTheme::Light] {
        let mut h = fixture(theme);
        let settings = format!("{:?}", h.app.settings);
        for _ in 0..3 {
            draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
        }
        click(&mut h, "和风天气");
        assert!(
            h.app.weather_source.selected == Provider::Qweather
                && h.app.weather_source.displayed == Provider::OpenMeteo
        );
        let text = |h: &H| {
            h.shapes
                .iter()
                .filter_map(
                    |s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_string()) } else { None },
                )
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(!text(&h).contains("19°") && !text(&h).contains("杭州"), "和风草稿不应混入默认源数据");
        assert!(text(&h).contains("先填写 Host / Key"));
        h.app.weather_source.host = "https://not-official.invalid".into();
        h.app.weather_source.key = "frontend-placeholder".into();
        click(&mut h, "测试连接");
        assert!(h.app.weather_source.message.unwrap().1);
        click(&mut h, "保存并启用");
        assert!(h.app.weather_source.displayed == Provider::OpenMeteo);
        click(&mut h, "免费额度详情");
        assert!(text(&h).contains("50,000"));
        assert!(!text(&h).contains("840") && !text(&h).contains("预估"));
        click(&mut h, "收起");
        assert!(!h.app.weather_source.config_open);
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
        assert!(!text(&h).lines().any(|line| line == "API Host"));
        assert!(text(&h).contains("和风城市") && text(&h).contains("保存并启用"));
        click(&mut h, "展开");
        assert!(h.app.weather_source.config_open);
        assert!(!text(&h).contains("frontend-placeholder"));
        assert_eq!(format!("{:?}", h.app.settings), settings);
        h.app.settings.save();
        let saved = std::fs::read_to_string(crate::model::config_dir().join("settings.txt")).unwrap();
        assert!(!saved.contains("frontend-placeholder"));
        click(&mut h, "配置教程");
        assert!(h.app.weather_source.tutorial_open);
        assert!(text(&h).contains("GeoAPI"));
        h.app.weather_source.close();
        assert!(h.app.weather_source.key.is_empty());
        assert!(!h.app.weather_source.tutorial_open);
    }
}

#[test]
fn qweather_apply_switches_only_after_validation_and_module_switch_controls_source_and_resident() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(SettingsTheme::Dark);
    h.app.weather_source.selected = Provider::Qweather;
    h.app.weather_source.config_open = false;
    h.app.weather_source.mock_verified();
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    click(&mut h, "保存并启用");
    assert!(h.app.weather_source.displayed == Provider::Qweather);
    assert!(h.app.weather.snapshot.is_none(), "切换后立即清除默认源天气");
    assert!(h.app.settings.weather_saved.is_empty(), "和风城市不能写进默认源列表");
    assert_eq!(h.app.weather_source.config.saved[0].position.label, "余杭");
    h.app.weather.snapshot = Some(crate::weather::Snapshot { place: "余杭".into(), ..Default::default() });
    assert!(h.app.weather_pill().is_some());
    h.app.settings.visible_pages[8] = false;
    h.app.weather_tick();
    assert!(h.app.weather_pill().is_none());
    assert!(!h.app.weather_source.client.as_ref().unwrap().gate.load(std::sync::atomic::Ordering::SeqCst));
    h.app.settings.visible_pages[8] = true;
    h.app.weather_tick();
    assert!(h.app.weather_source.client.as_ref().unwrap().gate.load(std::sync::atomic::Ordering::SeqCst));
    h.app.weather_source.selected = Provider::OpenMeteo;
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    click(&mut h, "应用 Open-Meteo");
    assert!(h.app.weather_source.displayed == Provider::OpenMeteo);
    assert!(!crate::qweather::Config::load().credential.is_empty(), "只切换来源应保留原凭据引用");
}

#[test]
fn qweather_disconnect_clears_local_reference_and_keeps_heartbeat_and_sync_isolated() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(SettingsTheme::Light);
    h.app.weather_source.selected = Provider::Qweather;
    h.app.weather_source.mock_verified();
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    click(&mut h, "保存并启用");
    let config = crate::qweather::Config::load();
    assert!(config.provider == Provider::Qweather && !config.credential.is_empty());
    let gate = h.app.weather_source.client.as_ref().unwrap().gate.clone();
    h.app.weather.snapshot = Some(crate::weather::Snapshot {
        place: "余杭".into(),
        temp: 23.0,
        position: config.location.map(|l| l.position),
        attributions: vec!["local-only".into()],
        hourly: vec![crate::weather::Hour::default()],
        ..Default::default()
    });
    let heartbeat = serde_json::to_string(&h.app.presence_out()).unwrap();
    assert!(heartbeat.contains("余杭") && heartbeat.contains("23.0"));
    let settings = crate::sync_settings::KEYS
        .iter()
        .filter_map(|k| crate::sync_settings::get(&h.app.settings, k))
        .collect::<Vec<_>>();
    for data in [heartbeat, serde_json::to_string(&settings).unwrap()] {
        for private in ["fake-test-key", "qweatherapi.com", "local-only", "hourly", config.credential.as_str()] {
            assert!(!data.contains(private));
        }
    }
    let saved = std::fs::read_to_string(crate::model::config_dir().join("weather-provider.json")).unwrap();
    assert!(!saved.contains("fake-test-key"));
    h.app.weather_source.config_open = true;
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
    }
    click(&mut h, "断开并清除本机 Key");
    let after = crate::qweather::Config::load();
    assert!(after.provider == Provider::OpenMeteo && after.credential.is_empty() && after.saved.len() == 1);
    assert!(h.app.weather_source.client.is_none() && !gate.load(std::sync::atomic::Ordering::SeqCst));
    assert!(h.app.weather.snapshot.is_none());
}

#[test]
fn both_weather_sources_render_twelve_hourly_columns_and_switch_back() {
    use chrono::TimeZone;
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let start = chrono::Local.with_ymd_and_hms(2026, 10, 28, 9, 0, 0).single().unwrap().timestamp();
    for provider in [Provider::OpenMeteo, Provider::Qweather] {
        let mut h = H::new();
        h.app.settings.pet = false;
        if provider == Provider::Qweather {
            qweather_data_fixture(&mut h);
        }
        let snapshot = h.app.weather.snapshot.get_or_insert_with(Default::default);
        snapshot.place = "杭州".into();
        snapshot.temp = 19.0;
        snapshot.hourly = (0..24)
            .map(|i| crate::weather::Hour {
                at: start + i * 3600,
                hour: (9 + i as u32) % 24,
                temp: Some(17.0 + i as f32),
                code: Some(2),
                day: i < 9,
                rain: Some(65),
                wind_scale: Some(3),
                wind_dir: Some(45),
            })
            .collect();
        h.app.show_page(crate::app::WEATHER_PAGE);
        h.hover(H::local(250.0, 65.0), 1.0);
        let point = h.ctx.read_response(egui::Id::new(("card", true, "weather-hourly-entry"))).unwrap().rect.center();
        h.click(point);
        h.hover(H::local(250.0, 65.0), 0.3);
        assert_eq!(h.app.page(), crate::app::WEATHER_PAGE, "{} 的逐小时入口不能误触页码", provider.name());
        assert!(h.app.weather.hourly_open, "{} 的逐小时入口应响应点击", provider.name());
        let texts = h
            .shapes
            .iter()
            .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text()) } else { None })
            .collect::<Vec<_>>();
        assert!(texts.contains(&"未来 12 小时") && texts.contains(&"现在") && texts.contains(&"20时"));
        assert_eq!(texts.iter().filter(|t| **t == "65%").count(), 12);
        h.click(H::local(314.0, 178.0));
        assert!(!h.app.weather.hourly_open && !h.app.weather.solar_open);
    }
}

#[test]
fn qweather_configuration_site_opens_developer_console() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for theme in [SettingsTheme::Dark, SettingsTheme::Light] {
        let mut h = fixture(theme);
        h.app.weather_source.selected = Provider::Qweather;
        for _ in 0..3 {
            draw(&mut h, vec![], egui::vec2(740.0, 980.0), 1.0);
        }
        let website = h
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "配置网站 ↗" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("配置标题旁应有控制台入口");
        let mut opened = None;
        for pressed in [true, false] {
            let (root, children) = draw(
                &mut h,
                vec![
                    egui::Event::PointerMoved(website),
                    egui::Event::PointerButton {
                        pos: website,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                egui::vec2(740.0, 980.0),
                1.0,
            );
            for out in std::iter::once(root).chain(children.into_iter().map(|(_, out)| out)) {
                opened = out
                    .platform_output
                    .commands
                    .into_iter()
                    .find_map(
                        |command| if let egui::OutputCommand::OpenUrl(url) = command { Some(url.url) } else { None },
                    )
                    .or(opened);
            }
        }
        assert_eq!(opened, Some("https://console.qweather.com/".into()), "配置网站应打开开发者控制台");
    }
}

#[test]
fn qweather_source_card_shows_account_free_quota_separately_from_local_usage() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = fixture(SettingsTheme::Dark);
    qweather_data_fixture(&mut h);
    h.app.weather_source.config_open = false;
    for _ in 0..3 {
        draw(&mut h, vec![], egui::vec2(740.0, 1200.0), 1.0);
    }
    let text = h
        .shapes
        .iter()
        .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text()) } else { None })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("本机本月已请求") && text.contains("免费额度 50,000 次"));
    assert!(!text.contains("5,000"), "来源卡不能把本机保护值写成账号免费额度");
}

#[test]
fn qweather_data_credit_opens_the_provider_site_in_forecast_and_solar_views() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for solar in [false, true] {
        let mut h = H::new();
        h.app.settings.pet = false;
        qweather_data_fixture(&mut h);
        h.app.show_page(8);
        h.app.weather.solar_open = solar;
        h.hover(H::local(300.0, 60.0), 1.0);
        assert!(h.shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t)if t.galley.text()=="QWeather")));
        assert!(h.app.weather.snapshot.as_ref().is_some_and(|s| s.days.len() == 7), "检查署名时必须实际显示和风数据");
        assert!(
            h.shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t)if t.galley.text().starts_with("预报 "))),
            "预报需标明自己的更新时间"
        );
        let point = h.ctx.read_response(egui::Id::new(("card", true, "weather-source"))).unwrap().rect.center();
        h.click(point);
        assert!(h.cmds.contains(&crate::app::Cmd::OpenUrl("https://www.qweather.com/".into())));
        assert_eq!(h.app.page(), 8);
    }
}
