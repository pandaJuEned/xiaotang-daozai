
#[test]
fn nos_courses_join_the_calendar_and_the_resident_bar_shows_the_next_one() {
    use super::{ENV_LOCK, H};
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    // 用「明天的固定时刻」造课：无论测试何时跑，date 与 start_time 都自洽，
    // 且一定在未来，下一节课的判定不会因跨天而失真。
    let tomorrow=(chrono::Local::now().date_naive()+chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    let event=|uid:&str,title:&str,start:&str,end:&str|crate::nos::Event{
        uid:uid.into(),kind:"course".into(),title:title.into(),date:tomorrow.clone(),
        start_time:start.into(),end_time:end.into(),all_day:false,
        location:"教三 402".into(),color:"#A8C0B8".into(),teacher:"张三".into(),
        course_id:uid.into(),semester_id:"s1".into(),week:Some(11),status:String::new()};
    let agenda=crate::nos::Agenda{
        semesters:vec![crate::nos::Semester{id:"s1".into(),name:"2026 春季".into(),week_start_day:"monday".into()}],
        events:vec![event("c1","信号与系统","09:00","09:40"),event("c2","数字逻辑","14:00","14:45")],at:0};
    h.app.set_nos_agenda(agenda);
    assert_eq!(h.app.nos_events.len(),2,"课表事件应转成统一事件模型");
    let tomorrow_date=chrono::NaiveDate::parse_from_str(&tomorrow,"%Y-%m-%d").unwrap();
    let entries=h.app.calendar_entries(tomorrow_date);
    let nos_entries=entries.iter().filter(|entry|entry.sources.contains(&crate::calendar_ui::Source::Nos)).count();
    assert_eq!(nos_entries,2,"课表应并入日程页");
    let next=h.app.nos_next_course(chrono::Local::now().timestamp());
    assert!(next.is_some(),"应能找出下一节课");
    assert_eq!(next.map(|e|e.title.as_str()),Some("信号与系统"));
    // 常驻栏：开启后应占一个槽位；关闭后不占。
    h.app.settings.show_course=true;
    h.frame(vec![]);
    assert!(h.app.resident.current().x[crate::bar_layout::COURSE].is_some(),"开启后课表槽应就位");
    h.app.settings.show_course=false;
    h.frame(vec![]);
    assert!(h.app.resident.current().x[crate::bar_layout::COURSE].is_none(),"关闭后课表槽应消失");
}

#[test]
fn nos_meeting_conversion_handles_all_day_and_missing_end() {
    use super::ENV_LOCK;
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let all_day=crate::nos::Event{uid:"m1".into(),kind:"meeting".into(),title:"导师约谈".into(),date:"2026-11-14".into(),
        start_time:String::new(),end_time:String::new(),all_day:true,location:"行政楼".into(),color:String::new(),teacher:String::new(),
        course_id:String::new(),semester_id:String::new(),week:None,status:String::new()};
    let meeting=crate::calendar_ui::nos_meeting(&all_day).expect("全天事件也应可转换");
    assert!(meeting.all_day);
    assert_eq!(meeting.end,None,"没有结束时间就不推测时长");
    let timed=crate::nos::Event{start_time:"08:00".into(),end_time:"09:40".into(),all_day:false,..all_day.clone()};
    let meeting=crate::calendar_ui::nos_meeting(&timed).expect("定时事件应可转换");
    assert!(!meeting.all_day);
    assert_eq!(meeting.at,"08:00");
    assert!(meeting.end.is_some_and(|end|end-meeting.start==100*60),"08:00-09:40 应为 100 分钟");
}

#[test]
fn nos_todos_join_the_todo_page_read_only_without_touching_local_todos() {
    use super::{ENV_LOCK, H};
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let event=|uid:&str,title:&str,date:&str,time:&str,status:&str|crate::nos::Event{
        uid:uid.into(),kind:"todo".into(),title:title.into(),date:date.into(),
        start_time:time.into(),end_time:String::new(),all_day:time.is_empty(),
        location:"说明".into(),color:String::new(),teacher:String::new(),
        course_id:String::new(),semester_id:String::new(),week:None,status:status.into()};
    let agenda=crate::nos::Agenda{
        semesters:vec![],
        events:vec![
            event("t1","写开题报告","2026-11-17","09:30","pending"),
            event("t2","交材料","2026-11-18","","done"),
            // 会议仍走原来的日程链路，不混进待办。
            event("m1","组会","2026-11-17","14:00",""),
        ],
        at:0};
    // 先把会议 kind 改回去（上面的闭包统一造 todo，单独修正这一条）。
    let mut events=agenda.events;
    events[2].kind="meeting".into();
    h.app.set_nos_agenda(crate::nos::Agenda{events,semesters:agenda.semesters,at:agenda.at});
    assert_eq!(h.app.nos_todos.len(),2,"只有 todo 事件进待办页");
    assert_eq!(h.app.nos_todos[0].text,"写开题报告");
    assert_eq!(h.app.nos_todos[0].due.as_deref(),Some("2026-11-17 09:30"));
    assert!(h.app.nos_todos[1].done_for(&chrono::Local::now().date_naive().format("%Y-%m-%d").to_string()),
        "NOS 已完成的待办在岛上标记为完成");
    // 本机待办不受影响：set_nos_agenda 前后条数不变，NOS 项不写回 todo.txt。
    assert!(h.app.todos.items.is_empty(),"NOS 待办不能写回本机清单");
    // 展开岛体切到待办页：NOS 待办的标题与 NOS 标签必须真的画出来。
    h.app.show_page(4);
    h.hover(H::local(300.0,60.0),0.8);
    let contains=|needle:&str|h.shapes.iter().any(|shape|matches!(&shape.shape,
        eframe::egui::Shape::Text(text) if text.galley.text().contains(needle)));
    assert!(contains("写开题报告"),"待办页应画出 NOS 待办标题");
    assert!(contains("交材料"),"第二条 NOS 待办也应可见");
    assert!(contains("NOS"),"NOS 待办应带来源标签");
}

#[test]
fn nos_event_status_helpers_and_wire_format() {
    let event=crate::nos::Event{
        uid:"t".into(),kind:"todo".into(),title:"任务".into(),date:"2026-11-17".into(),
        start_time:"09:30".into(),end_time:String::new(),all_day:false,
        location:String::new(),color:String::new(),teacher:String::new(),
        course_id:String::new(),semester_id:String::new(),week:None,status:"pending".into()};
    assert!(event.is_todo());
    assert!(!event.todo_done());
    let done=crate::nos::Event{status:"done".into(),..event.clone()};
    assert!(done.todo_done());
    let legacy=crate::nos::Event{status:String::new(),..event.clone()};
    assert!(!legacy.todo_done(),"老服务端没有 status 时按未完成处理");
    let course=crate::nos::Event{kind:"course".into(),..event};
    assert!(!course.is_todo());
}

#[test]
fn local_nos_server_settings_survive_a_round_trip_and_the_page_renders() {
    use super::{ENV_LOCK, H};
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.settings.nos_server_enabled=true;
    h.app.settings.nos_server_auto_start=true;
    h.app.settings.nos_server_dir="E:/dev/NOS/web".into();
    h.app.settings.nos_server_python="E:/dev/NOS/web/venv/Scripts/python.exe".into();
    h.app.settings.nos_server_host="127.0.0.1".into();
    h.app.settings.nos_server_port=8123;
    h.app.settings.save();
    let loaded=crate::model::Settings::load();
    assert!(loaded.nos_server_enabled && loaded.nos_server_auto_start);
    assert_eq!(loaded.nos_server_dir,"E:/dev/NOS/web");
    assert_eq!(loaded.nos_server_port,8123);
    let cfg=h.app.nos_server_config();
    assert_eq!(cfg.base_url(),"http://127.0.0.1:8123");
    assert_eq!(cfg.dir(),std::path::PathBuf::from("E:/dev/NOS/web"));
    assert!(cfg.uvicorn_args().windows(2).any(|pair|pair[0]=="--port" && pair[1]=="8123"));
    // 开启本地服务后，「课表」页签会多出整块控制区，必须仍能正常栅格化。
    h.app.settings_tab=15;h.app.open_settings();h.ctx.set_embed_viewports(false);
    for _ in 0..3 {
        let _=h.ctx.run(eframe::egui::RawInput::default(),|ctx|h.app.settings_ui(ctx,false));
    }
}

#[test]
fn nos_remote_mode_keeps_the_manually_entered_server_address() {
    use super::{ENV_LOCK, H};
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.settings.nos_server_enabled=false;
    h.app.settings.nos_base_url="http://192.168.1.10:8000".into();
    assert_eq!(h.app.nos_server_config().base_url(),format!("http://127.0.0.1:{}",crate::nos_server::DEFAULT_PORT));
    assert_eq!(h.app.nos_config().base_url,"http://192.168.1.10:8000",
        "关闭本地服务时岛仔只是客户端，不该改写手填的服务器地址");
}

#[test]
fn nos_meals_and_workouts_join_the_calendar_without_taking_the_next_course_slot(){
    use super::{ENV_LOCK,H};
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    // 同样用「明天」：早餐 08:40 早于 09:00 的课，若餐单被当成课，下一节课就会算错。
    let tomorrow=(chrono::Local::now().date_naive()+chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    let event=|uid:&str,kind:&str,title:&str,start:&str,end:&str,all_day:bool|crate::nos::Event{
        uid:uid.into(),kind:kind.into(),title:title.into(),date:tomorrow.clone(),
        start_time:start.into(),end_time:end.into(),all_day,
        location:"思源餐厅".into(),color:String::new(),teacher:String::new(),
        course_id:String::new(),semester_id:"s1".into(),week:Some(11),status:String::new()};
    let agenda=crate::nos::Agenda{
        semesters:vec![],
        events:vec![
            event("meal-1","meal","早餐 · 水煮蛋、豆浆","08:40","",false),
            event("meal-2","meal","加餐 · 苹果","","",true),
            event("workout-1","workout","运动 · 羽毛球","16:30","18:30",false),
            event("c1","course","信号与系统","09:00","09:40",false),
        ],at:0};
    h.app.set_nos_agenda(agenda);
    assert_eq!(h.app.nos_events.len(),4,"餐单与运动预约也要进日程，全天餐食不例外");
    let date=chrono::NaiveDate::parse_from_str(&tomorrow,"%Y-%m-%d").unwrap();
    let titles:Vec<&str>=h.app.calendar_entries(date).iter()
        .filter(|entry|entry.sources.contains(&crate::calendar_ui::Source::Nos))
        .map(|entry|entry.event.title.as_str()).collect();
    assert!(titles.contains(&"早餐 · 水煮蛋、豆浆"),"{titles:?}");
    assert!(titles.contains(&"运动 · 羽毛球"),"{titles:?}");
    assert!(titles.contains(&"加餐 · 苹果"),"没填时刻的餐食按全天事件进日程：{titles:?}");
    let all_day=h.app.nos_events.iter().find(|event|event.title=="加餐 · 苹果").expect("全天餐食");
    assert!(all_day.all_day,"没有时刻就不能编一个时刻出来");
    assert_eq!(h.app.nos_next_course(chrono::Local::now().timestamp()).map(|e|e.title.as_str()),
        Some("信号与系统"),"下一节课只能是课程，不能被早餐或运动预约抢走");
}

#[test]
fn nos_meetings_enter_the_calendar_but_todos_stay_on_the_todo_page(){
    use super::{ENV_LOCK,H};
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let day=(chrono::Local::now().date_naive()+chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    let event=|uid:&str,title:&str,kind:&str,start:&str,end:&str|crate::nos::Event{
        uid:uid.into(),kind:kind.into(),title:title.into(),date:day.clone(),
        start_time:start.into(),end_time:end.into(),all_day:false,
        location:"会议室".into(),color:String::new(),teacher:String::new(),
        course_id:String::new(),semester_id:"s1".into(),week:Some(11),status:String::new()};
    let agenda=crate::nos::Agenda{
        semesters:vec![crate::nos::Semester{id:"s1".into(),name:"2026 秋季".into(),week_start_day:"sunday".into()}],
        events:vec![
            event("m1","组会","meeting","14:30","16:10"),
            event("t1","写周报","todo","09:30",""),
        ],at:0};
    h.app.set_nos_agenda(agenda);
    assert_eq!(h.app.nos_events.len(),1,"会议进日程，待办不能混进日程");
    assert_eq!(h.app.nos_todos.len(),1,"待办只进待办页");
    let date=chrono::NaiveDate::parse_from_str(&day,"%Y-%m-%d").unwrap();
    let titles:Vec<&str>=h.app.calendar_entries(date).iter()
        .filter(|entry|entry.sources.contains(&crate::calendar_ui::Source::Nos))
        .map(|entry|entry.event.title.as_str()).collect();
    assert!(titles.contains(&"组会"),"NOS 会议应出现在日程页：{titles:?}");
    assert!(!titles.contains(&"写周报"),"NOS 待办不该在日程页重复出现：{titles:?}");
}

#[test]
fn nos_breaks_join_the_calendar_in_grey_without_taking_the_featured_slot(){
    use super::{ENV_LOCK,H};
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    // 用「今天 + 固定时刻」：日期跟着本机走，判断课间是否进行中时把 now 传进去，
    // 不受跑测试的时刻影响（跨零点也不会翻车）。
    let today=chrono::Local::now().date_naive().format("%Y-%m-%d").to_string();
    let event=|uid:&str,kind:&str,title:&str,start:&str,end:&str|crate::nos::Event{
        uid:uid.into(),kind:kind.into(),title:title.into(),date:today.clone(),
        start_time:start.into(),end_time:end.into(),all_day:false,
        location:String::new(),color:String::new(),teacher:String::new(),
        course_id:String::new(),semester_id:"s1".into(),week:Some(11),status:String::new()};
    let agenda=crate::nos::Agenda{
        semesters:vec![],
        events:vec![
            event("br1","break","课间休息","09:55","10:05"),
            event("c1","course","信号与系统","11:00","11:40"),
        ],at:0};
    h.app.set_nos_agenda(agenda);
    assert_eq!(h.app.nos_events.len(),1,"课间不能混进课程事件");
    assert_eq!(h.app.nos_breaks.len(),1,"课间单独存一份，便于标灰");
    let date=chrono::NaiveDate::parse_from_str(&today,"%Y-%m-%d").unwrap();
    let entries=h.app.calendar_entries(date);
    let brk=entries.iter().find(|entry|entry.event.title=="课间休息").expect("课间要进日程页");
    assert!(brk.sources.contains(&crate::calendar_ui::Source::NosBreak),"课间要有独立来源（灰色）");
    let now=crate::nos::wall_clock(&today,"10:00").expect("今天 10:00");
    assert!(h.app.current_calendar_event(now).is_none(),"课间不算「进行中日程」");
    assert_eq!(h.app.nos_current_break(now).map(|(left,_)|left),Some(5),"课间剩余 5 分钟");
    let text=h.app.resident_status_text(crate::bar_layout::COURSE,None,now,false);
    assert_eq!(text,"课间 5′","常驻栏课间显示倒计时：{text}");
    assert_eq!(h.app.resident_status_text(crate::bar_layout::COURSE,None,now+600,false),"11:00 信号与系统",
        "课间结束后回到「下一节课」");

    // 长空档（超过 60 分钟）仍算课间事件，但常驻栏不倒计时 ——
    // 否则午休那种几小时的空档会把「下一节课」从中午一直盖到晚上。
    h.app.set_nos_agenda(crate::nos::Agenda{
        semesters:vec![],
        events:vec![
            event("br2","break","课间休息","12:00","14:30"),
            event("c2","course","数字电路","15:00","15:45"),
        ],at:0});
    let noon=crate::nos::wall_clock(&today,"13:00").expect("今天 13:00");
    assert!(h.app.nos_current_break(noon).is_some(),"长空档仍是一条课间事件");
    assert_eq!(h.app.resident_status_text(crate::bar_layout::COURSE,None,noon,false),"15:00 数字电路",
        "长空档应显示下一节课，而不是几小时的课间倒计时");
}

#[test]
#[ignore="按需导出日程页里 NOS 餐单与运动预约的实际画面"]
fn nos_meal_calendar_preview(){
    use super::{ENV_LOCK,H};
    use eframe::egui;
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let dest=std::path::PathBuf::from(std::env::var_os("DAOZAI_NOS_PREVIEW_DIR").expect("需指定预览目录"));
    std::fs::create_dir_all(&dest).unwrap();
    let mut h=H::new();
    let day=chrono::NaiveDate::from_ymd_opt(2026,11,17).unwrap();
    h.app.calendar.view.day=day;
    h.app.calendar.view.month=crate::calendar::month_start(day);
    h.app.open_calendar(None);
    h.app.calendar.view.loaded=Some(crate::calendar::month_start(day));
    // 导出时展开「已结束」：白天的餐食到晚上都算结束，不展开只能看到「+ 已结束 N」。
    h.app.calendar.view.show_ended=true;
    let event=|uid:&str,kind:&str,title:&str,start:&str,end:&str,all_day:bool|crate::nos::Event{
        uid:uid.into(),kind:kind.into(),title:title.into(),date:"2026-11-17".into(),
        start_time:start.into(),end_time:end.into(),all_day,
        location:"思源餐厅".into(),color:String::new(),teacher:String::new(),
        course_id:String::new(),semester_id:"s1".into(),week:Some(11),status:String::new()};
    h.app.set_nos_agenda(crate::nos::Agenda{semesters:vec![],events:vec![
        event("meal-b","meal","早餐 · 水煮蛋、豆浆、菜包","08:40","",false),
        event("meal-l","meal","午餐 · 丰廷餐厅","11:30","",false),
        event("w1","workout","运动 · 羽毛球","16:30","18:30",false),
        event("meal-d","meal","晚餐 · 竞丰餐厅","18:25","",false),
        event("c1","course","微纳器件","19:10","21:45",false),
    ],at:0});
    let mut raster=crate::preview_raster::Raster::new(1280,600);
    for f in 0..90 {
        let t=f as f64/60.0;
        let raw=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(super::WIN_W,super::WIN_H))),time:Some(t),
            viewports:std::iter::once((egui::ViewportId::ROOT,egui::ViewportInfo{native_pixels_per_point:Some(2.0),..Default::default()})).collect(),..Default::default()};
        let env=super::Env{t,today:"2026-11-17".into(),date:"11月17日 周二".into(),clock:"20:50:00".into(),battery:Some(76),charging:false,..Default::default()};
        let out=h.ctx.run(raw,|ctx|{egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx,|ui|{let win=ui.max_rect();h.app.frame(ui,win,&env);});});
        raster.update_textures(&out.textures_delta);
        if f==89 {
            raster.buf.fill([0.035,0.055,0.09,1.0]);
            raster.draw(&h.ctx.tessellate(out.shapes,out.pixels_per_point),out.pixels_per_point);
            let mut rgba=Vec::new();raster.to_rgba8(&mut rgba);
            let image=image::RgbaImage::from_raw(1280,600,rgba).unwrap();
            image::imageops::crop_imm(&image,180,0,920,510).to_image().save(dest.join("calendar-nos-meals.png")).unwrap();
        }
        raster.free_textures(&out.textures_delta);
    }
}

#[test]
fn nos_connection_inputs_keep_typed_text_across_frames() {
    use super::{ENV_LOCK, H};
    use eframe::egui;
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.settings.nos_server_enabled=false;
    h.app.settings.nos_base_url.clear();
    let _=crate::nos::secrets::delete();

    fn draw(h:&mut H,events:Vec<egui::Event>)->Vec<egui::epaint::ClippedShape> {
        h.t+=1.0/60.0;
        h.ctx.run(egui::RawInput{
            screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(690.0,900.0))),
            time:Some(h.t),events,focused:true,..Default::default()
        },|ctx|{egui::CentralPanel::default().show(ctx,|ui|h.app.nos_settings(ui));}).shapes
    }
    fn label_center(shapes:&[egui::epaint::ClippedShape],label:&str)->egui::Pos2 {
        shapes.iter().find_map(|shape|match &shape.shape {
            egui::Shape::Text(text) if text.galley.text()==label && shape.clip_rect.contains(text.visual_bounding_rect().center()) =>
                Some(text.visual_bounding_rect().center()),
            _=>None,
        }).unwrap_or_else(||panic!("未找到标签：{label}"))
    }
    fn focus_field(h:&mut H,label:&str) {
        let pos={let shapes=draw(h,vec![]);let center=label_center(&shapes,label);egui::pos2(center.x+100.0,center.y)};
        draw(h,vec![egui::Event::PointerMoved(pos)]);
        draw(h,vec![egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:true,modifiers:Default::default()}]);
        draw(h,vec![egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:false,modifiers:Default::default()}]);
    }

    focus_field(&mut h,"服务器地址");
    let url="http://192.168.1.10:8000";
    draw(&mut h,vec![egui::Event::Text(url.into())]);
    draw(&mut h,vec![]);
    assert_eq!(h.app.nos_url_draft.as_deref(),Some(url),"地址应留在草稿里，而不是每帧从设置重建");

    focus_field(&mut h,"访问令牌");
    let token="long-random-token";
    draw(&mut h,vec![egui::Event::Text(token.into())]);
    draw(&mut h,vec![]);
    assert_eq!(h.app.nos_token_draft.as_deref(),Some(token),"令牌草稿同样要跨帧保留");

    let shapes=draw(&mut h,vec![]);
    let visible=|text:&str|shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(t)if t.galley.text()==text));
    assert!(visible(url),"地址输入后下一帧仍应可见");
    assert!(visible(token),"令牌输入后下一帧仍应可见");
}

/// 凭据库的说法要跟随平台：macOS 是「钥匙串」，Windows 是「凭据管理器」。
#[test]
fn credential_store_wording_matches_the_platform() {
    use super::{ENV_LOCK, H};
    let _g = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    let _ = crate::nos::secrets::delete();
    h.app.nos_token_draft = Some("pat-saved-for-wording".into());
    let _ = crate::nos::secrets::save("pat-saved-for-wording");
    h.ctx.set_embed_viewports(false);
    let out = h
        .ctx
        .run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| h.app.nos_settings(ui));
        });
    let texts: Vec<String> = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            eframe::egui::Shape::Text(text) => Some(text.galley.text().to_string()),
            _ => None,
        })
        .collect();
    let wanted = if cfg!(target_os = "macos") { "macOS 钥匙串" } else { "Windows 凭据管理器" };
    assert!(
        texts.iter().any(|text| text.contains(wanted)),
        "设置页应说明令牌存进{wanted}，实际文本：{texts:?}"
    );
    if let Some(dest) = std::env::var_os("DAOZAI_NOS_PREVIEW_DIR") {
        let dest = std::path::PathBuf::from(dest);
        std::fs::create_dir_all(&dest).unwrap();
        let mut raster = crate::preview_raster::Raster::new(690, 900);
        let out = h.ctx.run(
            eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::vec2(690.0, 900.0),
                )),
                ..Default::default()
            },
            |ctx| {
                eframe::egui::CentralPanel::default().show(ctx, |ui| h.app.nos_settings(ui));
            },
        );
        raster.update_textures(&out.textures_delta);
        raster.buf.fill([0.08, 0.09, 0.12, 1.0]);
        raster.draw(&h.ctx.tessellate(out.shapes, out.pixels_per_point), out.pixels_per_point);
        let mut rgba = Vec::new();
        raster.to_rgba8(&mut rgba);
        image::save_buffer(dest.join("nos-connection-macos.png"), &rgba, 690, 900, image::ColorType::Rgba8).unwrap();
    }
    let _ = crate::nos::secrets::delete();
}
