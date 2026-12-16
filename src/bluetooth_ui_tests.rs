use super::*;
use crate::{bt::{Device,DeviceKind,BatteryReading,BatterySource},app::MONITOR_PAGE};

fn fixture()->Vec<Device> {
    [("耳机",DeviceKind::Headphones,Some(82)),("MX Master 3S",DeviceKind::Mouse,Some(18)),("MX Keys Mini",DeviceKind::Keyboard,Some(64)),("桌面音箱",DeviceKind::Speaker,None)].into_iter().enumerate().map(|(i,(name,kind,battery))|Device{
        id:format!("device-{i}"),name:name.into(),kind,battery,reading:battery.map(|percent|BatteryReading::new(percent,BatterySource::Gatt,std::time::Instant::now(),None)),..Default::default()
    }).collect()
}
fn receiver_fixture()->Device {
    Device{id:"usb:test".into(),name:"罗技 Bolt 接收器".into(),kind:DeviceKind::Receiver24G,..Default::default()}
}

fn powered_receiver_fixture()->Device {
    Device{
        name:"VXE R1 系列无线接收器".into(),
        battery:Some(72),
        reading:Some(BatteryReading::new(72,BatterySource::UsbReceiver,std::time::Instant::now(),Some(true))),
        ..receiver_fixture()
    }
}
fn texts(h:&H)->Vec<String> {h.shapes.iter().filter_map(|s|if let egui::Shape::Text(t)=&s.shape{Some(t.galley.text().to_string())}else{None}).collect()}
fn open_page(h:&mut H) {h.app.open_wireless(None);h.hover(H::local(200.0,100.0),1.0);}
fn set_level(d:&mut Device,level:u8) {d.battery=Some(level);d.reading.as_mut().unwrap().percent=level;}

#[test]
fn monitor_wireless_entry_and_performance_details_keep_separate_navigation() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for monitoring in [false, true] {
        let mut h = H::new();
        h.receivers = vec![powered_receiver_fixture()];
        h.monitor = monitoring.then(crate::monitor::MonitorSnapshot::default);
        h.app.show_page(MONITOR_PAGE);
        h.hover(H::local(200.0, 100.0), 1.0);
        let button = |h: &H, id: &str| h.ctx.read_response(egui::Id::new(("card", true, id))).unwrap().rect;
        let wireless = button(&h, "monitor-wireless");
        let neighbor = button(&h, if monitoring { "monitor-performance" } else { "monitor-page-enable" });
        assert!(!wireless.intersects(neighbor));
        h.click(wireless.center());
        h.hover(H::local(200.0, 100.0), 1.0);
        assert!(h.app.wireless_open && texts(&h).iter().any(|s| s == "72%"));
        assert!(!texts(&h).iter().any(|s| s.contains("性能详情")));
        h.click(button(&h, "wireless-close").center());
        h.frame(vec![]);
        assert!(!h.app.wireless_open);
        if monitoring {
            h.click_text("性能详情  ›");
            h.frame(vec![]);
            assert!(texts(&h).iter().any(|s| s == "CPU 占用最高的程序"));
            assert!(!texts(&h).iter().any(|s| s.contains("无线设备")));
            h.click_text("返回总览");
            h.frame(vec![]);
            assert!(texts(&h).iter().any(|s| s.contains("无线设备")));
        }
    }
}

#[test]
fn wireless_resident_opens_the_selected_device_with_date_and_quota_visible() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    h.app.settings.clock_seconds = true;
    h.app.settings.resident_date = crate::model::ResidentDate::LunarOnly;
    h.app.settings.resident_order = vec![7,6,5,2,0,9,1];
    h.quota_accounts(4);
    h.bt = vec![fixture().remove(0)];
    h.receivers = vec![powered_receiver_fixture()];
    for _ in 0..60 { h.frame(vec![]); }
    let ring = |id: &str| h.ctx.read_response(egui::Id::new(("card", true, ("wireless-resident", id)))).unwrap().rect;
    let receiver = ring("usb:test");
    assert!(receiver.right() <= ring("device-0").left());
    assert!(h.hit.contains(receiver.center()));
    h.click(receiver.center());
    h.hover(H::local(200.0, 100.0), 1.0);
    assert_eq!(h.app.page(), MONITOR_PAGE);
    assert_eq!(h.app.wireless_focus.as_deref(), Some("usb:test"));
    assert!(texts(&h).iter().any(|s| s == "2.4G 接收器"));
}

#[test]
fn wireless_settings_migrate_without_syncing_local_devices() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _h = H::new();
    let dir = crate::model::config_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.txt"), "bluetooth_notifications=0\nclock_seconds=1\nshow_weather=0\n").unwrap();
    let mut settings = crate::model::Settings::load();
    assert!(!settings.wireless_battery && !settings.bluetooth_notifications);
    settings.wireless_battery = true;
    settings.bluetooth_pinned = vec!["usb:local".into()];
    settings.bluetooth_resident_custom = true;
    settings.save();
    let saved = crate::model::Settings::load();
    assert!(saved.wireless_battery && !saved.bluetooth_notifications);
    assert!(saved.clock_seconds && !saved.show_weather);
    assert_eq!(saved.bluetooth_pinned, ["usb:local"]);
    assert!(!crate::sync_settings::KEYS.contains(&"bluetooth_pinned"));
}

#[test]
fn wireless_custom_resident_persists_from_detail_toggle(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.app.settings.bluetooth_battery_notifications=false;open_page(&mut h);
    assert_eq!(h.app.wireless_devices.len(),4);assert!(h.app.notice.is_none());
    // 自动模式：只挑有电量读数的设备，电量低的在前，最多两台。
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-1","device-2"]);
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","device-0")))).unwrap();
    h.click(tile.rect.center());h.frame(vec![]);
    let pin=h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin","device-0")))).expect("详情应提供常驻显示开关");
    h.click(pin.rect.center());
    assert_eq!(h.app.wireless_focus.as_deref(),Some("device-0"));
    assert!(h.app.settings.bluetooth_resident_custom);
    assert_eq!(h.app.settings.bluetooth_pinned,vec!["device-0"]);
    let saved=crate::model::Settings::load();
    assert!(saved.bluetooth_resident_custom);assert_eq!(saved.bluetooth_pinned,vec!["device-0"]);
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-0"]);
    h.app.settings.show_bluetooth=false;h.frame(vec![]);assert!(h.app.wireless_resident().is_empty());
}


#[test]
fn wireless_auto_resident_can_be_turned_off_from_detail() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.app.settings.bluetooth_battery_notifications=false;
    open_page(&mut h);
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-1","device-2"]);
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","device-1")))).unwrap();
    h.click(tile.rect.center());h.frame(vec![]);
    let pin=h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin","device-1")))).unwrap();
    h.click(pin.rect.center());
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-2"]);
    h.app.settings=crate::model::Settings::load();
    h.frame(vec![]);
    assert!(h.app.settings.bluetooth_resident_custom);
    assert_eq!(h.app.settings.bluetooth_pinned,["device-2"]);
    h.click(pin.rect.center());
    assert!(h.app.wireless_resident().iter().any(|d|d.id=="device-1"));
}

#[test]
fn wireless_pin_can_restore_resident_from_the_island() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.bt=vec![fixture().remove(0)];
    h.app.settings.show_bluetooth=false;
    h.app.settings.bluetooth_notifications=false;
    open_page(&mut h);
    assert!(h.app.wireless_resident().is_empty());
    let pin=h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin","device-0")))).unwrap();
    h.click(pin.rect.center());
    assert_eq!(h.app.wireless_resident()[0].id,"device-0");
    h.click(pin.rect.center());
    assert!(h.app.wireless_resident().is_empty());
}

#[test]
fn wireless_history_does_not_suppress_disconnect_notifications(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.frame(vec![]);
    h.bt[0].connected=false;h.t+=3.0;h.frame(vec![]);
    assert!(h.app.notice.as_ref().is_some_and(|a|a.bluetooth==Some((DeviceKind::Headphones,false))));
    assert_eq!(h.app.wireless_devices.len(),4);assert_eq!(h.app.bt_shown.len(),3);
}

#[test]
fn wireless_rings_show_unknown_compact_and_paging(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    for i in 4..6 {let mut d=h.bt[1].clone();d.id=format!("device-{i}");d.name=format!("第 {i} 台");h.bt.push(d);}
    open_page(&mut h);
    let t=texts(&h);assert!(t.iter().any(|s|s=="···"),"未上报电量用小点占位");assert!(!t.iter().any(|s|s.contains(" / ")),"6 台以内一页放下");
    let boxes:Vec<_>=(0..6).map(|i|h.ctx.read_response(egui::Id::new(("card",true,("wireless-device",format!("device-{i}"))))).unwrap().rect).collect();
    assert!(boxes.windows(2).all(|p|(p[0].top()-p[1].top()).abs()<0.1&&p[0].right()<=p[1].left()+0.1),"紧凑排法仍在同一行且不重叠");
    for id in ["nav-l","nav-r"] {
        let arrow=h.ctx.read_response(egui::Id::new(("card",true,id))).unwrap().interact_rect;
        assert!(boxes.iter().all(|tile|!tile.intersect(arrow).is_positive()),"无线设备的点击区域不能盖住翻页箭头");
    }
    let mut d=h.bt[1].clone();d.id="device-6".into();h.bt.push(d);h.frame(vec![]);h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="1 / 2"),"7 台以上每页 4 台");
    h.click(H::local(348.0,175.0));assert_eq!(h.app.wireless_offset,1);
    h.bt.truncate(2);h.frame(vec![]);assert_eq!(h.app.wireless_offset,0);
}

#[test]
fn wireless_detail_explains_which_battery_data_is_missing() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.bt=vec![fixture().remove(0)];
    h.app.settings.bluetooth_notifications=false;
    open_page(&mut h);
    assert!(texts(&h).iter().any(|s|s=="82%"));
    assert!(texts(&h).iter().any(|s|s=="充电状态未知"));

    h.bt[0].reading.as_mut().unwrap().charging=Some(false);
    h.frame(vec![]);
    assert!(!texts(&h).iter().any(|s|matches!(s.as_str(),"充电状态未知"|"充电中")));

    h.bt[0].battery=None;
    h.bt[0].reading=None;
    h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="正在读取电量"),"刚连上、还没读到电量时显示正在读取");
    assert!(!texts(&h).iter().any(|s|s=="充电状态未知"));
    // 超过读取宽限期仍没有电量：按已连接显示，不再是灰色的“正在读取”。
    h.t+=10.0;h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="正在读取电量"),"15 秒内仍按正在读取显示");
    h.t+=6.0;h.frame(vec![]);
    let t=texts(&h);
    assert!(t.iter().any(|s|s=="已连接")&&t.iter().any(|s|s=="设备没有提供电量"));
    assert!(!t.iter().any(|s|s=="正在读取电量"));
}

#[test]
fn wireless_airpods_detail_shows_case_without_headphone_levels() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let now=std::time::Instant::now();
    let mut case=BatteryReading::new(40,BatterySource::AirPods,now,Some(true));
    case.approximate=true;
    h.bt=vec![Device{
        id:"mac:001122334455".into(),name:"AirPods Pro".into(),kind:DeviceKind::EarbudsStemTips,
        airpods_supported:true,
        airpods:Some(crate::bt::AirPodsBattery{left:None,right:None,case:Some(case),headset:None}),
        ..Device::default()
    }];
    open_page(&mut h);
    let labels=texts(&h);
    for label in ["左耳","右耳","充电盒","≈40%","常驻显示"] {
        assert!(labels.iter().any(|text|text==label),"缺少 {label}");
    }
    assert_eq!(labels.iter().filter(|text|text.as_str()=="未知").count(),2);
    assert!(h.app.wireless_devices[0].battery.is_none(),"盒电量不能充当耳机电量");

    h.bt[0].airpods.as_mut().unwrap().case.as_mut().unwrap().observed=now-crate::bt::FRESH_FOR-std::time::Duration::from_secs(1);
    h.frame(vec![]);
    let labels=texts(&h);
    assert!(!labels.iter().any(|text|text=="≈40%"));
    assert_eq!(labels.iter().filter(|text|text.as_str()=="未知").count(),3);
}

#[test]
fn wireless_receiver_shows_presence_and_stays_out_of_resident_controls() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.bt=vec![fixture().remove(0)];
    h.app.settings.bluetooth_resident_custom=true;
    h.app.settings.bluetooth_pinned=vec!["usb:test".into(),"device-0".into()];
    h.receivers=vec![receiver_fixture()];
    open_page(&mut h);
    let t=texts(&h);
    assert!(t.iter().any(|s|s=="已连接")&&t.iter().any(|s|s=="2.4G"),"接收器一插上就是已连接，并带 2.4G 角标");
    assert!(!t.iter().any(|s|s=="···"));
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-0"]);

    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","usb:test")))).unwrap();
    h.click(tile.rect.center());
    h.frame(vec![]);
    assert_eq!(h.app.wireless_focus.as_deref(),Some("usb:test"));
    let labels=texts(&h);
    for label in ["罗技 Bolt 接收器","已连接","2.4G","2.4G 接收器 · 电量未知"] {
        assert!(labels.iter().any(|s|s==label),"缺少 {label}");
    }
    assert!(!labels.iter().any(|s|matches!(s.as_str(),"常驻显示"|"充电状态未知"|"正在读取电量")));

    h.t+=1.0/60.0;
    let out=h.ctx.run(egui::RawInput{time:Some(h.t),screen_rect:Some(Rect::from_min_size(Pos2::ZERO,egui::vec2(640.0,390.0))),..Default::default()},|ctx|{
        egui::CentralPanel::default().show(ctx,|ui|h.app.wireless_resident_settings(ui));
    });
    h.shapes=out.shapes;
    let settings_labels=texts(&h);
    assert!(settings_labels.iter().any(|s|s.contains("耳机 · 82%")));
    assert!(!settings_labels.iter().any(|s|s.contains("Bolt")));

    h.receivers.clear();
    h.frame(vec![]);
    assert!(h.app.wireless_focus.is_none());
    assert!(!texts(&h).iter().any(|s|s=="2.4G"));
}

#[test]
fn wireless_receiver_shows_valid_battery_and_falls_back_to_unknown() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.receivers=vec![powered_receiver_fixture()];
    open_page(&mut h);
    assert!(texts(&h).iter().any(|s|s=="72%"));
    assert!(!texts(&h).iter().any(|s|s=="2.4G"));
    h.app.wireless_focus=Some("usb:test".into());
    h.frame(vec![]);
    let labels=texts(&h);
    for label in ["72%","充电中","2.4G 接收器"] {
        assert!(labels.iter().any(|s|s==label),"缺少 {label}");
    }
    assert!(!labels.iter().any(|s|s=="2.4G"),"详情有读数时也不应显示角标");
    h.receivers[0]=receiver_fixture();
    h.frame(vec![]);
    let labels=texts(&h);
    assert!(labels.iter().any(|s|s=="2.4G 接收器 · 电量未知"));
    assert!(labels.iter().any(|s|s=="2.4G"));
    assert!(!labels.iter().any(|s|s=="0%"||s=="72%"));
}

#[test]
#[cfg(windows)]
fn wireless_native_receiver_readings_reach_list_detail_and_resident() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for (id, level, icon) in [
        ("VID_258A&PID_01BB", 50, DeviceKind::Keyboard),
        ("VID_373B&PID_11D9", 95, DeviceKind::Mouse),
        ("VID_0461&PID_4EC0", 66, DeviceKind::Mouse),
    ] {
        let mut h=H::new();
        h.app.settings.bluetooth_battery_notifications=false;
        let receiver=crate::bt::native_receiver_fixture(id,level);
        let label=format!("{level}%");
        // Two devices force the real list mode; a single device opens detail directly.
        let other=if id=="VID_258A&PID_01BB" {"VID_373B&PID_11D9"} else {"VID_258A&PID_01BB"};
        h.receivers=vec![receiver.clone(),crate::bt::native_receiver_fixture(other,76)];
        open_page(&mut h);
        assert!(texts(&h).contains(&label));
        assert!(!texts(&h).iter().any(|s|s=="2.4G"));
        assert_eq!(h.app.wireless_devices[0].icon_kind(),icon);
        let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device",receiver.id.as_str())))).unwrap();
        h.click(tile.rect.center());
        h.frame(vec![]);
        assert_eq!(h.app.wireless_focus.as_deref(),Some(receiver.id.as_str()));
        assert!(texts(&h).contains(&label));
        assert!(!texts(&h).iter().any(|s|s=="2.4G"));
        assert_eq!(h.app.wireless_resident().iter().find(|d|d.id==receiver.id).unwrap().icon_kind(),icon);
    }
}

#[test]
fn wireless_receiver_zero_percent_is_not_an_unknown_reading() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let mut mouse=powered_receiver_fixture();
    mouse.receiver_icon_kind=Some(DeviceKind::Mouse);
    set_level(&mut mouse,0);
    h.receivers=vec![mouse];
    open_page(&mut h);
    let labels=texts(&h);
    assert!(labels.iter().any(|s|s=="0%"));
    assert!(!labels.iter().any(|s|s=="2.4G"));
    assert_eq!(h.app.wireless_devices[0].icon_kind(),DeviceKind::Mouse);
}

#[test]
fn wireless_powered_receiver_can_pin_and_recovers_after_reconnect() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.settings.bluetooth_battery_notifications=false;
    let mut powered=powered_receiver_fixture();
    powered.id="usb:test#mouse".into();
    powered.receiver_icon_kind=Some(DeviceKind::Mouse);
    set_level(&mut powered,0);
    let unknown=receiver_fixture();
    h.receivers=vec![powered.clone(),unknown.clone()];
    open_page(&mut h);
    let resident_ids=|h:&H| h.app.wireless_resident().into_iter().map(|d|d.id).collect::<Vec<_>>();
    assert_eq!(resident_ids(&h),[powered.id.clone()],"自动常驻纳入有效的 0% 读数");
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device",powered.id.as_str())))).unwrap();
    h.click(tile.rect.center());
    h.frame(vec![]);
    let pin=h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin",powered.id.as_str())))).expect("有电量的接收器详情应有常驻开关");
    h.click(pin.rect.center());
    assert!(resident_ids(&h).is_empty());
    h.click(pin.rect.center());
    assert_eq!(resident_ids(&h),[powered.id.clone()]);
    assert_eq!(crate::model::Settings::load().bluetooth_pinned,[powered.id.clone()]);

    h.t+=1.0/60.0;
    let out=h.ctx.run(egui::RawInput{time:Some(h.t),screen_rect:Some(Rect::from_min_size(Pos2::ZERO,egui::vec2(640.0,390.0))),..Default::default()},|ctx|{
        egui::CentralPanel::default().show(ctx,|ui|h.app.wireless_resident_settings(ui));
    });
    h.shapes=out.shapes;
    let labels=texts(&h);
    assert!(labels.iter().any(|s|s.contains(&powered.name)&&s.contains("0%")));
    assert!(!labels.iter().any(|s|s.contains(&unknown.name)));

    let mut stale=powered.clone();
    stale.reading.as_mut().unwrap().observed-=crate::bt::FRESH_FOR+std::time::Duration::from_secs(1);
    h.receivers=vec![stale,unknown.clone()];
    h.frame(vec![]);
    assert!(resident_ids(&h).is_empty(),"旧读数不应继续上岛");
    h.receivers=vec![unknown.clone()];
    h.frame(vec![]);
    assert!(resident_ids(&h).is_empty());
    assert_eq!(h.app.settings.bluetooth_pinned,[powered.id.clone()],"断读或拔掉设备不能清掉手动勾选");
    h.receivers=vec![powered.clone(),unknown];
    h.frame(vec![]);
    assert_eq!(resident_ids(&h),[powered.id]);
}

#[test]
fn wireless_page_tracks_receiver_extensions_without_losing_bluetooth_or_builtin_receivers() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let bluetooth=fixture().remove(0);
    let builtin=receiver_fixture();
    let extension=Device{id:"usb:extension".into(),name:"扩展接收器".into(),..builtin.clone()};
    h.bt=vec![bluetooth.clone()];
    h.receivers=vec![builtin.clone()];
    open_page(&mut h);
    let check=|h:&mut H,enabled:bool|{
        // USB 工作线程始终返回内置型号，仅在启用时追加兼容包识别出的型号。
        h.receivers=vec![builtin.clone()];
        if enabled {
            h.receivers.push(extension.clone());
        }
        h.frame(vec![]);
        let expected:Vec<_>=std::iter::once(&bluetooth).chain(h.receivers.iter()).collect();
        assert_eq!(h.app.wireless_devices.iter().collect::<Vec<_>>(),expected);
        let labels=texts(h);
        assert!(labels.iter().any(|s|s=="82%"));
        assert_eq!(labels.iter().filter(|s|s.as_str()=="2.4G").count(),h.receivers.len());
    };
    check(&mut h,false);
    check(&mut h,true);
    h.app.wireless_focus=Some(extension.id.clone());
    check(&mut h,false);
    assert!(h.app.wireless_focus.is_none());
}

#[test]
fn wireless_detail_marks_charging_with_text_only_when_fresh(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.bt[2].reading.as_mut().unwrap().charging=Some(true);
    open_page(&mut h);h.app.wireless_focus=Some("device-2".into());h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="充电中"));
    let reading=h.bt[2].reading.as_mut().unwrap();
    reading.source=BatterySource::Windows;
    reading.charging=None;
    reading.value_since=reading.observed-std::time::Duration::from_secs(240);
    h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="充电中"));
    assert!(texts(&h).iter().any(|s|s=="读数已保持 4 分钟"));
    assert_eq!(crate::bluetooth_ui::color(&h.bt[2],None),crate::bluetooth_ui::level_color(64));
    h.bt[2].reading.as_mut().unwrap().observed-=std::time::Duration::from_secs(181);h.frame(vec![]);
    assert!(!texts(&h).iter().any(|s|s=="充电中"),"过期读数不能继续显示充电状态");
}

#[test]
fn wireless_rings_stay_centered_with_two_to_four_devices(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for count in 2..=4 {
        let mut h=H::new();h.bt=fixture();h.bt.truncate(count);h.app.settings.bluetooth_notifications=false;
        open_page(&mut h);
        let boxes:Vec<_>=(0..count).map(|i|h.ctx.read_response(egui::Id::new(("card",true,("wireless-device",format!("device-{i}"))))).unwrap().rect).collect();
        let center=(boxes.first().unwrap().left()+boxes.last().unwrap().right())/2.0;
        assert!((center-H::local(PW/2.0,0.0).x).abs()<0.5,"{count} 台设备应整组居中");
    }
    let mut h=H::new();h.bt=fixture();h.bt.truncate(1);h.app.settings.bluetooth_notifications=false;open_page(&mut h);
    assert!(h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin","device-0")))).is_some(),"只有一台时直接显示详情");
    assert!(h.ctx.read_response(egui::Id::new(("card",true,"wireless-back"))).is_none(),"单台详情不需要返回");
}

#[test]
fn wireless_device_opens_and_returns_inside_island(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.bt=fixture();open_page(&mut h);
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","device-1")))).unwrap();
    h.click(tile.rect.center());
    assert_eq!(h.app.wireless_focus.as_deref(),Some("device-1"));
    h.frame(vec![]);
    let back=h.ctx.read_response(egui::Id::new(("card",true,"wireless-back"))).unwrap();
    h.click(back.rect.center());
    assert!(h.app.wireless_focus.is_none());
    assert_eq!(h.app.page(),MONITOR_PAGE);

    for point in [H::local(112.0,100.0),H::local(212.0,101.0)] {
        h.frame(vec![]);
        h.click(tile.rect.center());
        assert_eq!(h.app.wireless_focus.as_deref(),Some("device-1"));
        h.click(point);
        assert!(h.app.wireless_focus.is_none(),"再点详情中的电量环或读数应返回列表");
        assert_eq!(h.app.page(),MONITOR_PAGE);
    }
}

#[test]
fn ring_only_resident_shows_numbers_for_low_or_charging(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.app.settings.bluetooth_resident_custom=true;h.app.settings.bluetooth_pinned=vec!["device-0".into(),"device-1".into()];
    h.app.settings.bluetooth_resident_style=1;set_level(&mut h.bt[1],15);
    h.frame(vec![]);
    let t=texts(&h);assert!(t.iter().any(|s|s=="15%"),"偏低的设备显示数字");assert!(!t.iter().any(|s|s=="82%"),"电量充足的只显示环");
    let narrow=h.app.wireless_bar_width();
    h.app.settings.bluetooth_resident_style=0;h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="82%"));assert!(h.app.wireless_bar_width()>narrow);
}

#[test]
fn battery_events_notify_once_and_respect_setting(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.bt[2].reading.as_mut().unwrap().charging=Some(false);
    h.bt[0].reading.as_mut().unwrap().charging=Some(false);
    let sent=|h:&H,body:&str|h.app.history.iter().filter(|a|a.body==body).count();
    set_level(&mut h.bt[1],21);h.frame(vec![]);
    set_level(&mut h.bt[1],19);h.t+=1.0;h.frame(vec![]);
    assert_eq!(sent(&h,"MX Master 3S · 电量偏低 · 19%"),1,"跌入偏低时提示");
    assert!(h.app.wireless_fx.get("device-1").is_some_and(|fx|fx.nudge.is_some()&&fx.morph.is_some_and(|m|m.0==21)));
    set_level(&mut h.bt[1],21);h.t+=3.0;h.frame(vec![]);
    set_level(&mut h.bt[1],19);h.t+=3.0;h.frame(vec![]);
    assert_eq!(sent(&h,"MX Master 3S · 电量偏低 · 19%"),1,"10 分钟内不重复提示");
    h.bt[2].reading.as_mut().unwrap().charging=Some(true);h.t+=1.0;h.frame(vec![]);
    assert_eq!(sent(&h,"MX Keys Mini · 开始充电 · 64%"),1);
    h.app.settings.bluetooth_battery_notifications=false;
    h.bt[0].reading.as_mut().unwrap().charging=Some(true);h.t+=1.0;h.frame(vec![]);
    assert_eq!(sent(&h,"耳机 · 开始充电 · 82%"),0,"关闭电量提示后不再提示");
}

#[test]
fn wireless_unknown_charge_preserves_transitions_and_full() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.bt=vec![fixture().remove(0)];
    h.bt[0].reading.as_mut().unwrap().charging=Some(true);
    h.frame(vec![]);
    for charge in [None,Some(true),None] {
        h.t+=610.0;
        let r=h.bt[0].reading.as_mut().unwrap();
        r.source=if charge.is_none(){BatterySource::Windows}else{BatterySource::Gatt};
        r.charging=charge;h.frame(vec![]);
        assert!(h.app.wireless_fx.get("device-0").is_none_or(|fx|fx.plug.is_none()&&fx.unplug.is_none()));
    }
    set_level(&mut h.bt[0],100);h.frame(vec![]);
    assert!(!h.app.history.iter().any(|a|a.body.contains("已充满")));
    let r=h.bt[0].reading.as_mut().unwrap();r.source=BatterySource::Gatt;r.charging=Some(false);
    h.frame(vec![]);
    let fx=&h.app.wireless_fx["device-0"];
    assert!(fx.unplug.is_some()&&fx.full.is_some());
    assert!(h.app.history.iter().any(|a|a.body.contains("已充满")));
}

#[test]
fn wireless_first_low_and_disabled_module() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.bt=vec![fixture().remove(0)];
    h.app.settings.bluetooth_notifications=false;
    let reading=h.bt[0].reading.as_mut().unwrap();
    reading.source=BatterySource::AirPods;
    reading.approximate=true;
    let reading=h.bt[0].reading.take();h.bt[0].battery=None;h.frame(vec![]);
    h.bt[0].reading=reading;set_level(&mut h.bt[0],8);h.frame(vec![]);
    assert!(h.app.alerts.iter().chain(h.app.notice.iter()).any(|a|a.body.contains("即将耗尽")&&a.body.ends_with("≈8%")));
    h.t+=610.0;h.frame(vec![]);
    assert_eq!(h.app.history.iter().filter(|a|a.body.contains("即将耗尽")).count(),1);
    h.app.settings.bluetooth_notifications=true;
    h.app.settings.visible_pages[MONITOR_PAGE]=false;
    set_level(&mut h.bt[0],25);h.frame(vec![]);set_level(&mut h.bt[0],19);h.frame(vec![]);
    assert!(!h.app.history.iter().any(|a|a.body.contains("电量偏低")));
}

#[test]
fn wireless_cross_source_threshold_keeps_color_and_events_stable() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for threshold in [10,20,50] {
        let mut h=H::new();h.bt=vec![fixture().remove(0)];
        h.app.settings.bluetooth_notifications=false;
        let previous=crate::bluetooth_ui::level_color(threshold);
        for (source,level) in [(BatterySource::Windows,threshold),(BatterySource::Gatt,threshold-1),
                (BatterySource::Gatt,threshold-1),(BatterySource::Windows,threshold),(BatterySource::Gatt,threshold-1)] {
            set_level(&mut h.bt[0],level);
            h.bt[0].reading.as_mut().unwrap().source=source;
            h.t+=3.0;h.frame(vec![]);
            assert_eq!(h.app.wireless_devices[0].battery,Some(level));
            assert_eq!(crate::bluetooth_ui::color(&h.bt[0],h.app.wireless_fx.get("device-0")),previous);
            let warnings=h.app.history.iter().filter(|a|a.body.contains("即将耗尽")||a.body.contains("电量偏低")).count();
            assert_eq!(warnings,usize::from(threshold==10));
        }
        set_level(&mut h.bt[0],threshold-2);h.frame(vec![]);
        assert_eq!(crate::bluetooth_ui::color(&h.bt[0],h.app.wireless_fx.get("device-0")),crate::bluetooth_ui::level_color(threshold-2));
    }
}

#[test]
fn reading_age_switches_to_hours_and_days(){
    use crate::bluetooth_ui::duration_text;
    for (secs,text) in [(0,"0 秒"),(59,"59 秒"),(60,"1 分钟"),(3599,"59 分钟"),(3600,"1 小时"),(5*3600+7*60,"5 小时 7 分钟"),(86399,"23 小时 59 分钟"),(86400,"1 天"),(3*86400+5*3600,"3 天")] {
        assert_eq!(duration_text(secs),text,"{secs} 秒");
    }
}

#[test]
fn xbox_five_segments_reach_wireless_detail_and_resident() {
    use crate::bt::XboxBattery;
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let xbox=Device {
        id:"xbox:fixture".into(),name:"Xbox 无线手柄".into(),kind:DeviceKind::Gamepad,
        xbox_battery:Some(XboxBattery::Medium),..Default::default()
    };
    h.receivers=vec![xbox, powered_receiver_fixture()];
    open_page(&mut h);
    assert!(texts(&h).contains(&"72%".into()));
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","xbox:fixture")))).unwrap();
    h.click(tile.rect.center());
    h.frame(vec![]);
    assert!(texts(&h).contains(&"电量中等".into()));
    assert!(texts(&h).contains(&"Xbox 无线适配器".into()));
    assert!(!texts(&h).iter().any(|label|label.contains('%')));
    assert!(h.app.wireless_resident().iter().any(|device|device.id=="xbox:fixture"));

    for (level,segments) in [(XboxBattery::High,4),(XboxBattery::Full,5)] {
        h.receivers[0].xbox_battery=Some(level);
        h.frame(vec![]);
        let lit=h.shapes.iter().filter(|shape|matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.fill==crate::theme::GREEN)).count();
        assert_eq!(lit,segments);
    }

    h.receivers[0].xbox_battery=Some(XboxBattery::Unknown);
    h.frame(vec![]);
    assert!(texts(&h).contains(&"未上报电量".into()));
    assert!(!h.app.wireless_resident().iter().any(|device|device.id=="xbox:fixture"));
}
