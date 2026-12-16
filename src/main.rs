#![cfg_attr(windows, windows_subsystem = "windows")]
//! Windows 外壳：无边框透明窗口 + 托盘 + 系统数据，界面全部交给 `daozai::app::App`。

use eframe::egui::{self, Color32, Pos2};
use daozai::app::{self, App, Cmd, Env, Options};
use daozai::smtc;
#[cfg(windows)]
use daozai::messenger::{self,OpenError,TaskbarEvent};
use daozai::poll_clock::PollClock;
use std::time::{Duration, Instant};

mod diagnostics;
mod graphics;

struct Shell {
    app: App,
    t0: Instant,
    #[cfg(windows)]
    frame_at: Instant,
    media: smtc::Shared,
    seek_rx: Option<(&'static str,std::sync::mpsc::Receiver<bool>)>,
    media_control:Option<smtc::ControlWorker>,
    music_volume_rx:Option<(String,std::sync::mpsc::Receiver<bool>)>,
    _resource_monitor:Option<daozai::resources::Monitor>,
    resource_at:PollClock,
    guard_notified:bool,
    media_enabled: smtc::Poller,
    /// 刚点过播放控制或音量时，短时间内按最快频率采样，让按钮状态及时回显。
    media_fast_until: Option<Instant>,
    placed: bool,
    placement_at: PollClock,
    placement_scale: f32,
    /// 上次定位时的目标屏幕与水平位置；变化后立即重新定位，不等下一次轮询。
    /// 上次定位时的目标屏幕、水平位置、停靠边、避让顶栏与岛体大小。
    placement_key: (String, i32, daozai::model::Dock, bool, i32),
    /// 上一次「自动纠偏」的时间与次数：设备持续拒绝落位时逐步退避，避免每秒重发命令。
    #[cfg(target_os = "macos")]
    placement_retry: (Option<std::time::Instant>, u32),
    win_x: f32,
    sys: (Option<u8>, bool, PollClock),
    #[cfg(windows)]
    system_state: daozai::system::Snapshot,
    #[cfg(windows)]
    system_ready: bool,
    #[cfg(windows)]
    system_rx: std::sync::mpsc::Receiver<daozai::system::Observation>,
    fullscreen: Option<daozai::display_layout::Bounds>,
    input_state:daozai::input::Monitor,
    #[cfg(windows)]
    input_keys:Option<daozai::input::Shortcuts>,
    #[cfg(windows)]
    incoming: Option<daozai::system::Notifications>,
    #[cfg(windows)]
    messengers:messenger::Runtime,
    #[cfg(windows)]
    unread_at:PollClock,
    #[cfg(windows)]
    opening_messenger:Option<(app::Unread,Instant)>,
    /// 后台线程正在唤起消息客户端。
    #[cfg(windows)]
    tray_opening:Option<(app::Unread,std::sync::mpsc::Receiver<Result<messenger::Target,OpenError>>)>,
    #[cfg(any(windows, target_os = "macos"))]
    hidden: bool,
    /// 毛玻璃皮肤的背景亮度采样（仅毛玻璃皮肤运行）。
    #[cfg(windows)]
    backdrop: Option<daozai::backdrop::Sampler>,
    #[cfg(windows)]
    native: Option<daozai::native::Window>,
    #[cfg(target_os = "macos")]
    native: Option<daozai::native_mac::Window>,
    /// 毛玻璃皮肤的背景亮度采样（macOS 版）。
    #[cfg(target_os = "macos")]
    backdrop: Option<daozai::native_mac::Backdrop>,
    /// 菜单栏图标（macOS 上的「托盘」）。持有到进程结束。
    #[cfg(target_os = "macos")]
    menubar: Option<objc2::rc::Retained<daozai::native_mac::MenuTarget>>,
    #[cfg(windows)]
    tray: Option<daozai::tray::Tray>,
    #[cfg(any(windows, target_os = "macos"))]
    autostart: bool,
    /// v0.5.4：蓝牙音频设备（后台线程推送）与音量回声的静默窗口。
    #[cfg(windows)]
    bt_rx: Option<daozai::bt::Service>,
    #[cfg(windows)]
    receiver_rx: Option<daozai::bt::Service>,
    receivers: Vec<daozai::bt::Device>,
    bt: Vec<daozai::bt::Device>,
    bt_ready: bool,
    volume_quiet: PollClock,
    /// v0.5.5：邮件收信服务（工作线程），以及上次同步给它的账号/开关快照。
    /// 邮箱模块开启时才存在；关闭后收信与整理线程随之退出。
    mail: Option<daozai::mail::Service>,
    mail_sig: Option<(bool, u32, Vec<daozai::mail::Account>)>,
    /// v0.5.6：日程（CalDAV）服务与上次下发的配置。
    /// 日程模块开启时才存在。
    cal: Option<daozai::calendar::Service>,
    cal_sig: Option<(Vec<daozai::calendar::Config>, bool)>,
    /// 置物架模块开启且记录剪贴板时才监听系统剪贴板。
    clipboard_watch: Option<daozai::clipboard::Watcher>,
    quota: daozai::quota::Service,
    quota_sig: Option<(bool,Vec<daozai::quota::Account>)>,
    quota_at: PollClock,
    /// P2/P3：系统监控采集服务与最近一帧快照（Windows 与 macOS 各有一套采集层，
    /// 对外是同一个 `Service` 接口，外壳无需区分平台）。
    /// 配置只有一份，放在 `app.monitor_cfg`，设置页与托盘共用，避免两处不同步。
    monitor: Option<daozai::monitor::Service>,
    monitor_state: Option<daozai::monitor::MonitorSnapshot>,
    /// 课表服务（NOS）。跨平台，配置就绪且开关打开时才存在。
    nos: Option<daozai::nos::Service>,
    /// 「测试连接」的结果通道。
    nos_test_rx: Option<std::sync::mpsc::Receiver<String>>,
    /// 「生活数据写入」的结果通道：成功时让 NOS 服务重拉一次快照。
    nos_life_write_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// 本机 NOS Web 独立服务：岛仔拉起的 uvicorn 进程，置 None 即停止。
    nos_server: Option<daozai::nos_server::Server>,
    /// 「随岛仔启动」只尝试一次，避免每帧重复拉起。
    nos_server_auto_done: bool,
    /// 服务状态探测的节流时钟。
    nos_server_at: PollClock,
    /// 后台探测结果通道；界面只读 `app.nos_server_status`。
    nos_server_probe_rx: Option<std::sync::mpsc::Receiver<daozai::nos_server::Status>>,
    /// 启动后的「就绪」回执通道。
    nos_server_ready_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// 多机同步服务：默认关闭，接入 NOS 后由配置开关启动。
    sync: Option<daozai::sync::Service>,
    /// 「测试连接」的结果通道。
    sync_test_rx: Option<std::sync::mpsc::Receiver<String>>,
    /// 「删除设备」的结果通道：(是否成功, 提示文字)。
    sync_forget_rx: Option<std::sync::mpsc::Receiver<(bool, String)>>,
    /// 待办对账节流：500ms 一次，扫描当前 todo.txt 与上次同步快照的差异。
    sync_pump: PollClock,
    /// 本机天气 / 监控的 presence 快照；UI 线程更新，同步线程读取。
    presence: std::sync::Arc<std::sync::Mutex<daozai::sync::PresenceOut>>,
}

const MODULE_OFF:&str="该功能已在「页面管理」中关闭";

impl Shell {
    /// 按模块开关启停后台服务：关闭的模块不保留任何线程，重新开启时从头对齐配置。
    fn reconcile_modules(&mut self,ctx:&egui::Context){
        {
            // 资源保护熔断时一并停掉采样，与其他后台任务同一策略。
            // 页面被关掉、又没开常驻栏网速与监控窗口时停采样，符合「关闭的功能不在后台运行」。
            let wanted = self.app.module_on(app::MONITOR_PAGE)
                || self.app.settings.show_net_speed
                || self.app.settings.show_temperature
                || self.app.monitor_open;
            let on=self.app.monitor_cfg.enabled && wanted && !daozai::resources::GUARD.tripped();
            if on!=self.monitor.is_some() {
                self.monitor=if on {
                    Some(daozai::monitor::Service::start(ctx.clone(),self.app.monitor_cfg.clone(),self.app.settings.elevated_sensors))
                } else { None };
                if !on {self.monitor_state=None;}
            }
        }
        let mail_on=self.app.module_on(app::MAIL_PAGE);
        if mail_on!=self.mail.is_some() {self.mail=mail_on.then(daozai::mail::Service::start);self.mail_sig=None;}
        let cal_on=self.app.module_on(app::CALENDAR_PAGE);
        if cal_on!=self.cal.is_some() {self.cal=cal_on.then(daozai::calendar::Service::start);self.cal_sig=None;}
        // 课表：配置就绪（地址 + 令牌都有）且开关打开时才起线程。
        // 令牌在凭据管理器里，取不到时视为未配置，不留空转的线程。
        // 开关关着时连凭据都不读：macOS 上每次读钥匙串都是一次可能弹授权框的访问。
        let nos_cfg=if self.app.settings.nos_enabled {self.app.nos_config()} else {daozai::nos::Config::default()};
        let nos_on=self.app.settings.nos_enabled && nos_cfg.ready();
        if nos_on!=self.nos.is_some() {
            self.nos=if nos_on {Some(daozai::nos::Service::start(ctx.clone(),nos_cfg))} else {None};
            if !nos_on {
                self.app.nos_error=None;self.app.nos_life_error=None;
                self.app.nos_events.clear();self.app.nos_breaks.clear();
                self.app.nos_todos.clear();self.app.nos_matters.clear();
                self.app.nos_agenda=None;self.app.nos_life=None;
            }
        }
        // 多机同步：与课表同一个 NOS，但走独立开关、独立凭据与独立线程。
        // 关闭时不读 device.json / 凭据管理器，保持「本地模式零变化」。
        let sync_wanted=self.app.settings.sync_enabled;
        let sync_cfg=if sync_wanted {self.app.sync_config()} else {daozai::sync::Config::default()};
        let sync_on=sync_wanted && sync_cfg.ready();
        if sync_on!=self.sync.is_some() {
            self.sync=if sync_on {Some(daozai::sync::Service::start(ctx.clone(),sync_cfg,self.app.sync.clone(),std::sync::Arc::clone(&self.presence)))} else {None};
            if !sync_on {self.app.sync.connected=false;self.app.sync.ready=false;self.app.sync.error=None;}
        }
        let clipboard_on=self.app.clipboard_active();
        if clipboard_on!=self.clipboard_watch.is_some() {
            self.clipboard_watch=if clipboard_on {let ctx=ctx.clone();daozai::clipboard::watch(self.app.clipboard.clone(),move||ctx.request_repaint())}else{None};
        }
    }

    #[cfg(windows)]
    fn confirm_messenger_open(&mut self,unread:app::Unread)->bool{
        let foreground=self.messengers.foreground(&[unread.source]);
        if !self.app.confirm_messenger_open(unread,foreground){return false;}
        self.messengers.viewed_client(unread.source,unread.pid);
        true
    }

    #[cfg(windows)]
    fn clear_exited_messengers(&mut self,ctx:&egui::Context){
        for unread in self.messengers.exited(&self.app.pending_messengers){
            messenger::windows::trace(format!("清除已退出的{}提醒 账号 {}",unread.source.name(),unread.pid));
            if self.tray_opening.as_ref().is_some_and(|(target,_)|*target==unread) || self.opening_messenger.is_some_and(|(target,_)|target==unread){
                self.app.messenger_unavailable(format!("{} 账号已退出",unread.source.name()));
            }
            self.app.discard_unread(unread);
            ctx.request_repaint();
        }
        self.unread_at=PollClock::now();
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        diagnostics::graphics(cc);
        let running_compat=cc.wgpu_render_state.is_some();
        diagnostics::startup("加载本地配置");
        let mut app = App::new(&cc.egui_ctx, Options::default());
        app.render_compat_running=running_compat;
        {
            // P4：网卡列表只在启动时取一次，热插拔后重启生效（与设置页下拉共用）。
            app.monitor_interfaces = daozai::monitor::list_interfaces()
                .into_iter().map(|i|(i.index,i.name)).collect();
        }
        #[cfg(feature="record")] let quota_demo=std::env::var("DAOZAI_QUOTA_DEMO").is_ok();
        #[cfg(not(feature="record"))] let quota_demo=false;
        diagnostics::startup("初始化额度配置");
        if !quota_demo{app.quota_initialize();}
        diagnostics::startup("启动剪贴板记录");
        if std::env::args().any(|arg|arg=="--settings"){app.open_settings();}
        if std::env::args().any(|arg|arg=="--calendar"){app.open_calendar(None);}
        #[cfg(feature="record")]
        if std::env::var("DAOZAI_MAIL_DEMO").is_ok(){app.mail_demo();}
        #[cfg(feature="record")]
        if std::env::var("DAOZAI_CAL_DEMO").is_ok(){app.calendar_demo();}
        #[cfg(feature="record")]
        if let Ok(mode)=std::env::var("DAOZAI_QUOTA_DEMO"){app.quota_demo(&mode);}
        diagnostics::startup("初始化媒体和托盘");
        let media = smtc::shared();
        let media_enabled=smtc::spawn_poller(media.clone(),cc.egui_ctx.clone());
        media_enabled.store(app.settings.visible_pages[0],std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        let autostart = daozai::tray::autostart_enabled();
        #[cfg(target_os = "macos")]
        let autostart = daozai::native_mac::autostart_enabled();
        #[cfg(windows)]
        let tray = app.start_tray(daozai::tray::State {
            pet: app.settings.pet,
            minimal: app.settings.minimal,
            autostart,
            monitor: app.monitor_open,
        });
        diagnostics::startup("初始化通知监听");
        #[cfg(windows)]
        let incoming=if app.settings.read_notifications {match daozai::system::connect_with_settings(cc.egui_ctx.clone(),&app.settings){Ok(rx)=>Some(rx),Err(e)=>{app.listener_status=format!("Windows 无法读取通知：{}",e.code());None}}}else{None};
        // 音频、网络与输入法查询由后台完成，避免首帧等待系统服务。
        diagnostics::startup("创建后台采样与窗口");
        let initial_input=None;
        #[cfg(windows)] let system_state=daozai::system::Snapshot::default();
        #[cfg(windows)] let system_rx=daozai::system::observe(cc.egui_ctx.clone(),system_state.clone(),initial_input);
        // 岛体大小只作用于主窗口，在首帧之前生效，避免启动时先按 100% 闪一下。
        #[cfg(any(windows, target_os = "macos"))] eframe::set_root_viewport_scale(app.settings.island_scale());
        Self {
            app,
            t0: Instant::now(),
            #[cfg(windows)]
            frame_at: Instant::now(),
            media,
            seek_rx: None,
            media_control:None,
            music_volume_rx:None,
            _resource_monitor:daozai::resources::Monitor::start(daozai::model::config_dir().join("diagnostics")),
            resource_at:PollClock::default(),
            guard_notified:false,
            media_enabled,
            media_fast_until: None,
            placed: false,
            placement_at: PollClock::default(),
            placement_scale: 0.0,
            placement_key: (String::new(), 0, daozai::model::Dock::Top, true, 1000),
            #[cfg(target_os = "macos")]
            placement_retry: (None, 0),
            win_x: 0.0,
            sys: (None, false, PollClock::default()),
            #[cfg(windows)]
            system_state,
            #[cfg(windows)] system_ready:false,
            #[cfg(windows)] system_rx,
            fullscreen:None,
            input_state:daozai::input::Monitor::new(initial_input),
            #[cfg(windows)] input_keys:daozai::input::Shortcuts::start(),
            #[cfg(windows)] incoming,
            #[cfg(windows)] messengers:Default::default(),
            #[cfg(windows)] unread_at:PollClock::default(),
            #[cfg(windows)] opening_messenger:None,
            #[cfg(windows)] tray_opening:None,
            #[cfg(any(windows, target_os = "macos"))] hidden:false,
            #[cfg(windows)] backdrop:None,
            #[cfg(windows)]
            native: daozai::native::Window::new(cc),
            #[cfg(target_os = "macos")]
            native: daozai::native_mac::Window::new(cc),
            #[cfg(target_os = "macos")] backdrop: None,
            #[cfg(target_os = "macos")] menubar: daozai::native_mac::install_menubar(autostart),
            #[cfg(windows)]
            tray,
            #[cfg(any(windows, target_os = "macos"))]
            autostart,
            #[cfg(windows)]
            bt_rx: None,
            #[cfg(windows)]
            receiver_rx: None,
            receivers: Vec::new(),
            bt: Vec::new(),
            bt_ready: false,
            volume_quiet: PollClock::default(),
            mail: None,
            mail_sig: None,
            cal: None,
            cal_sig: None,
            clipboard_watch: None,
            quota: daozai::quota::Service::start(), quota_sig: None, quota_at: PollClock::default(),
            monitor: None,
            monitor_state: None,
            nos: None,
            nos_test_rx: None,
            nos_life_write_rx: None,
            nos_server: None,
            nos_server_auto_done: false,
            nos_server_at: PollClock::default(),
            nos_server_probe_rx: None,
            nos_server_ready_rx: None,
            sync: None,
            sync_test_rx: None,
            sync_forget_rx: None,
            sync_pump: PollClock::default(),
            presence: std::sync::Arc::new(std::sync::Mutex::new(Default::default())),
        }
    }

    /// 启动本机 NOS Web 服务，并把课表地址自动对齐到这台服务。
    /// 令牌与课表客户端共用一份凭据：既注入给 uvicorn 当 `NOS_API_TOKEN`，也用于拉数据。
    fn nos_server_start(&mut self, ctx: &egui::Context) {
        let mut cfg = self.app.nos_server_config();

        // 首次使用不该卡在「目录/令牌没填」上：目录能自动探测，令牌能自动生成。
        // 生成的令牌写进同一份凭据，服务端与客户端从此天然对齐，用户无需手工编随机串。
        if cfg.work_dir.trim().is_empty() {
            if let Some(dir) = daozai::nos_server::detect_work_dir() {
                cfg.work_dir = dir.to_string_lossy().into_owned();
                self.app.settings.nos_server_dir = cfg.work_dir.clone();
                self.app.settings.save();
            }
        }
        let token = match daozai::nos::secrets::ensure_token() {
            Ok(value) => value,
            Err(error) => {
                self.app.nos_server_note = Some(format!("无法准备访问令牌：{error}"));
                return;
            }
        };
        cfg.token = token;

        // 刚点过「重启」时旧进程的监听端口可能还没释放，短暂等一下再判定是否重复启动。
        for _ in 0..10 {
            if !daozai::nos_server::port_open(cfg.host(), cfg.port) { break; }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.app.settings.nos_base_url = cfg.base_url();
        // 地址被自动对齐后，设置页下次绘制要重新载入草稿，不能继续显示旧的手填值。
        self.app.reset_nos_url_draft();
        self.app.settings.nos_enabled = true;
        self.app.settings.save();
        match daozai::nos_server::start(&cfg) {
            Ok(server) => {
                let pid = server.pid;
                self.nos_server = Some(server);
                let mut status = self.app.nos_server_status.starting();
                status.pid = Some(pid);
                self.app.nos_server_status = status;
                self.app.nos_server_note = Some(format!(
                    "正在启动…（PID {pid}）；日志 {}", cfg.log_path().display()
                ));
                // uvicorn 首次启动可能要几秒，等待放在后台，不卡住界面。
                let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
                self.nos_server_ready_rx = Some(rx);
                let task_ctx = ctx.clone();
                let _ = std::thread::Builder::new()
                    .name("daozai-nos-server-ready".into())
                    .spawn(move || {
                        let deadline = Instant::now() + Duration::from_secs(20);
                        loop {
                            if daozai::nos_server::ping(&cfg.base_url(), &cfg.token).is_ok() {
                                let _ = tx.send(Ok("NOS Web 服务已就绪，课表开始同步".into()));
                                break;
                            }
                            if Instant::now() >= deadline {
                                let _ = tx.send(Err(format!(
                                    "20 秒内未就绪，请查看日志 {}", cfg.log_path().display()
                                )));
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(400));
                        }
                        task_ctx.request_repaint();
                    });
            }
            Err(error) => {
                self.app.nos_server_note = Some(format!("启动失败：{error}"));
            }
        }
    }

    /// 停止服务。若进程是上次会话遗留的（本次岛仔没有句柄），按 PID 文件里记录的
    /// 进程号停止进程树，不提供任意 PID 的清理入口。
    fn nos_server_stop(&mut self) {
        if self.nos_server.take().is_some() {
            self.app.nos_server_note=Some("已停止 NOS Web 服务".into());
            self.app.say("已停止 NOS Web 服务");
        } else {
            let cfg = self.app.nos_server_config();
            if let Some(record) = daozai::nos_server::read_pid(&cfg.pid_path()) {
                daozai::nos_server::stop_pid(record.pid);
                let _ = std::fs::remove_file(cfg.pid_path());
                let note=format!("已停止遗留的 NOS Web 进程（PID {}）", record.pid);
                self.app.nos_server_note=Some(note.clone());
                self.app.say(note);
            } else {
                self.app.nos_server_note=Some("当前没有由岛仔启动的 NOS Web 服务".into());
                self.app.say("当前没有由岛仔启动的 NOS Web 服务");
                return;
            }
        }
        self.app.nos_server_status = daozai::nos_server::Status::default();
        self.nos_server_ready_rx = None;
    }

    /// 纠偏是否该再试一次。连续失败时逐步退避（1s → 2s → 4s …，上限 30s）。
    ///
    /// 每次下发位置命令都会让 AppKit 把主窗口提到前面，可能抢走设置窗口的键盘焦点。
    /// 正常情况一两次就落位；若系统持续拒绝（例如屏幕正在切换分辨率），退避可以
    /// 避免每秒都打扰一次，同时仍然会一直重试，不会像旧实现那样永久停在错的位置。
    #[cfg(target_os = "macos")]
    fn placement_retry_due(&self, base: Duration) -> bool {
        let (at, tries) = self.placement_retry;
        let Some(at) = at else { return true };
        let exponent = tries.min(5); // 2^5 = 32，倍率封顶
        let interval = base.saturating_mul(1u32 << exponent).min(Duration::from_secs(30));
        at.elapsed() >= interval
    }

    /// 处理菜单栏图标的点击（macOS 上的托盘）。
    #[cfg(target_os = "macos")]
    fn poll_menubar(&mut self, ctx: &egui::Context) {
        for event in daozai::native_mac::take_events() {
            match event {
                daozai::native_mac::MenuEvent::Settings => self.app.open_settings(),
                daozai::native_mac::MenuEvent::ToggleAutostart => {
                    let want = !self.autostart;
                    match daozai::native_mac::set_autostart(want) {
                        Ok(()) => {
                            self.autostart = want;
                            self.app.say(if want { "已设为登录时启动" } else { "已取消登录时启动" });
                        }
                        Err(error) => self.app.say(error),
                    }
                }
                daozai::native_mac::MenuEvent::Quit => {
                    self.app.save_window_before_exit();
                    std::process::exit(0);
                }
            }
            ctx.request_repaint();
        }
    }

    #[cfg(windows)]
    fn poll_tray(&mut self) {
        use daozai::tray::{self, Event};
        let events = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for e in events {
            match e {
                Event::OpenSettings=>self.app.open_settings(),
                Event::OpenCalendar=>self.app.open_calendar(None),
                Event::TogglePet => {
                    self.app.set_pet(!self.app.settings.pet);
                    self.app.say(if self.app.settings.pet { "吉祥物已打开" } else { "吉祥物已关闭" });
                }
                Event::ToggleMinimal => {
                    self.app.set_minimal(!self.app.settings.minimal);
                    self.app.say(if self.app.settings.minimal { "极简刘海已打开" } else { "极简刘海已关闭" });
                }
                Event::ToggleAutostart => {
                    let want = !self.autostart;
                    match tray::set_autostart(want) {
                        Ok(()) => {
                            self.autostart = want;
                            self.app.say(if want { "已设为开机启动" } else { "已取消开机启动" });
                        }
                        Err(e) => self.app.say(e),
                    }
                }
                Event::ToggleMonitor => {
                    self.app.monitor_open = !self.app.monitor_open;
                    // 关闭时顺手关掉穿透，否则下次打开会点不动窗口。
                    if !self.app.monitor_open { self.app.monitor_click = false; }
                    self.app.say(if self.app.monitor_open { "监控窗口已打开" } else { "监控窗口已关闭" });
                }
            }
        }
        if let Some(t) = &self.tray {
            t.sync(tray::State { pet: self.app.settings.pet, minimal: self.app.settings.minimal, autostart: self.autostart, monitor: self.app.monitor_open });
        }
    }

    fn env(&mut self, ctx: &egui::Context) -> Env {
        if let Some((source,rx))=&self.music_volume_rx {
            if let Ok(success)=rx.try_recv() {
                if !success && self.media.lock().is_ok_and(|media|media.source==*source) {
                    self.app.say("音乐应用音量暂不可调，请稍后重试");
                }
                self.music_volume_rx=None;
            }
        }
        let (clock, today, date) = local_now();
        // 电量变化很慢，每 5 秒读一次就够
        if self.sys.2.ready(Duration::from_secs(5)) {
            let (b, c) = read_power();
            if self.app.settings.show_battery && self.sys.0.is_some() && self.sys.1!=c && self.app.settings.system_hud {self.app.alert(if c {"电源已连接"}else{"已切换电池供电"},b.map(|v|format!("当前电量 {v}%")).unwrap_or_else(||"桌面电源状态已更新".into()),5,false);}
            if self.app.settings.show_battery && b.is_some_and(|v|v<=20) && !c && self.sys.0.is_some_and(|v|v>20) {self.app.alert("电量偏低",format!("剩余 {}% · 请连接电源",b.unwrap()),5,true);}
            self.sys = (b, c, PollClock::now());
        }
        let ppp = ctx.pixels_per_point();
        let origin = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min).unwrap_or(Pos2::new(self.win_x, 0.0));
        #[cfg(windows)]
        let origin=self.native.as_ref().and_then(|w|w.logical_origin(ppp)).unwrap_or(origin);
        #[cfg(target_os = "macos")]
        let origin=self.native.as_ref().and_then(|w|w.logical_origin()).unwrap_or(origin);
        let cursor = cursor_logical(ppp).map(|(x, y)| Pos2::new(x - origin.x, y - origin.y));
        // 所在屏幕换算到窗口逻辑坐标，供通知详情等浮层避开屏幕边缘。
        #[cfg(windows)]
        let screen=daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id).map(|d|{
            // 与岛体摆放用同一范围：避开顶栏后，拖动换边和浮层都以顶栏下沿为顶边。
            let b=daozai::display_layout::placement_bounds(d,self.app.settings.avoid_top_bar);
            egui::Rect::from_min_max(Pos2::new(b.left as f32/ppp-origin.x,b.top as f32/ppp-origin.y),Pos2::new(b.right as f32/ppp-origin.x,b.bottom as f32/ppp-origin.y))
        });
        // macOS 与 Windows 同一口径：屏幕范围用逻辑点，原点减去窗口原点得到窗口内坐标。
        #[cfg(target_os = "macos")]
        let screen=daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id).map(|d|{
            let b=daozai::display_layout::placement_bounds(d,self.app.settings.avoid_top_bar);
            egui::Rect::from_min_max(Pos2::new(b.left as f32-origin.x,b.top as f32-origin.y),Pos2::new(b.right as f32-origin.x,b.bottom as f32-origin.y))
        });
        #[cfg(not(any(windows, target_os = "macos")))]
        let screen=None;
        #[cfg(windows)]
        let (backdrop,glass_blur)=(self.backdrop.as_ref().and_then(|b|b.color()),self.native.as_ref().is_some_and(|w|w.blur_active()));
        // macOS 没有系统级窗口模糊：毛玻璃按采样到的背景色做纯色着色，`glass_blur` 恒为 false。
        #[cfg(target_os = "macos")]
        let (backdrop,glass_blur)=(self.backdrop.as_ref().and_then(|b|b.color()),false);
        #[cfg(not(any(windows, target_os = "macos")))]
        let (backdrop,glass_blur)=(None,false);
        Env {
            t: self.t0.elapsed().as_secs_f64(),
            clock,
            today,
            date,
            battery: self.sys.0,
            charging: self.sys.1,
            network: {
                #[cfg(windows)] {Some(self.system_state.network)}
                #[cfg(not(windows))] {None}
            },
            cursor,
            idle_seconds: {
                #[cfg(windows)] {Some(daozai::system::idle_seconds())}
                #[cfg(not(windows))] {None}
            },
            screen_locked: {
                #[cfg(windows)] {daozai::system::screen_locked()}
                #[cfg(not(windows))] {false}
            },
            fullscreen_hidden: {
                #[cfg(any(windows, target_os = "macos"))] {self.hidden}
                #[cfg(not(any(windows, target_os = "macos")))] {false}
            },
            browser_at_top: {
                #[cfg(windows)] {if self.app.settings.browser_minimal {self.native.as_mut().and_then(|native|native.browser_at_top(&self.app.settings))}else{None}}
                #[cfg(not(windows))] {None}
            },
            media: self.media.lock().map(|m| m.clone()).unwrap_or_default(),
            volume: {
                #[cfg(windows)] {self.system_state.volume}
                #[cfg(not(windows))] {None}
            },
            bt: self.bt.clone(),
            receivers: self.receivers.clone(),
            bt_ready: self.bt_ready,
            screen,
            backdrop,
            glass_blur,
            opaque_surface: {
                #[cfg(windows)] {self.native.as_ref().is_some_and(|w|w.opaque_surface())}
                #[cfg(not(windows))] {false}
            },
            monitor: self.monitor_state,
            nos: self.app.nos_agenda.clone(),
        }
    }
}

impl eframe::App for Shell {
    fn raw_input_hook(&mut self,_ctx:&egui::Context,input:&mut egui::RawInput) {
        if input.viewport_id==egui::ViewportId::ROOT {self.app.filter_todo_input(input);}
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.resource_at.ready(Duration::from_secs(30)){
            let (count,bytes)={let textures=ctx.tex_manager();let textures=textures.read();(textures.num_allocated(),textures.allocated().map(|(_,info)|info.bytes_used()).sum())};
            daozai::resources::TEXTURES.store(count,std::sync::atomic::Ordering::Relaxed);
            daozai::resources::TEXTURE_BYTES.store(bytes,std::sync::atomic::Ordering::Relaxed);
            daozai::resources::GALLEYS.store(ctx.fonts(|fonts|fonts.num_galleys_in_cache()),std::sync::atomic::Ordering::Relaxed);
            self.resource_at=PollClock::now();
        }
        let guarded=daozai::resources::GUARD.tripped();
        if guarded && !self.guard_notified {
            // 资源保护熔断：停止音乐会话轮询（含封面、网易云日志）与歌词查询，保住用户电脑，重启后恢复。
            self.guard_notified=true;self.app.opts.fetch_lyrics=false;
            self.app.alert("岛仔已暂停音乐功能","检测到资源占用异常，已暂停读取音乐信息和歌词。重启岛仔即可恢复；诊断记录在数据目录的 diagnostics 文件夹。",0,false);
        }
        self.media_enabled.store(self.app.settings.visible_pages[0] && !guarded,std::sync::atomic::Ordering::Relaxed);
        if self.media_fast_until.is_some_and(|until|Instant::now()>=until){self.media_fast_until=None;}
        self.media_enabled.set_interval(if self.media_fast_until.is_some(){smtc::POLL_FAST}else{self.app.media_poll_interval()});
        // 设置里改了岛体大小：下一帧起主窗口按新倍率栅格化，定位逻辑随像素比变化同步调整画布。
        #[cfg(any(windows, target_os = "macos"))] eframe::set_root_viewport_scale(self.app.settings.island_scale());
        #[cfg(windows)]
        {
            // 用帧间隔限制刷新，绕过部分 Intel 驱动在垂直同步中的忙等待。
            let delay=Duration::from_secs_f64(1.0/60.0).saturating_sub(self.frame_at.elapsed());
            if !delay.is_zero(){std::thread::sleep(delay);}
            self.frame_at=Instant::now();
        }
        #[cfg(windows)]
        self.poll_tray();
        #[cfg(target_os = "macos")]
        self.poll_menubar(ctx);
        #[cfg(windows)]
        let foreground_changed=daozai::native::take_foreground_change();
        #[cfg(windows)]
        if foreground_changed {
            // 切到别的程序：收起，并在光标离开前不再自动展开
            self.app.foreground_changed();
        }
        #[cfg(windows)]
        let offset=self.app.placement_offset();
        // 拖动时位置不取整，按万分之一比例比较，窗口逐帧平滑跟随。
        #[cfg(windows)]
        let placement_key=(self.app.settings.display_id.clone(),(offset*10000.0).round() as i32,self.app.settings.dock,self.app.settings.avoid_top_bar,(self.app.settings.island_scale()*1000.0).round() as i32);
        #[cfg(windows)]
        if !self.placed || self.placement_scale!=ctx.pixels_per_point() || self.placement_key!=placement_key || self.placement_at.ready(Duration::from_secs(1)) {
            // 只有位置变化时沿用已知屏幕，避免拖动中每帧枚举显示器。
            let offset_only=self.placed && self.placement_scale==ctx.pixels_per_point() && !self.placement_at.ready(Duration::from_secs(1))
                && (&self.placement_key.0,self.placement_key.2,self.placement_key.3)==(&placement_key.0,placement_key.2,placement_key.3);
            if !offset_only {
                self.placement_at=PollClock::now();
                self.app.displays=daozai::display_layout::connected();
            }
            self.placement_scale=ctx.pixels_per_point();
            self.placement_key=placement_key;
            let display=daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id);
            if display.is_some_and(|d|self.native.as_ref().is_some_and(|w|w.place_on_display(self.placement_scale,daozai::display_layout::placement_bounds(d,self.app.settings.avoid_top_bar),offset,self.app.settings.dock))) {
                if !self.placed {diagnostics::startup("目标屏幕物理坐标定位完成，已请求显示");}
                self.placed=true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            } else if self.t0.elapsed()>=Duration::from_secs(2) {
                // Do not leave a hidden startup window forever when monitor discovery fails.
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
        }
        #[cfg(target_os = "macos")]
        {
            let offset=self.app.placement_offset();
            // 岛体大小（80%–140%）与 Windows 一致：界面按倍率栅格化，窗口画布同步放大。
            let island_scale=self.app.settings.island_scale();
            let placement_key=(self.app.settings.display_id.clone(),(offset*10000.0).round() as i32,self.app.settings.dock,self.app.settings.avoid_top_bar,(island_scale*1000.0).round() as i32);
            if !self.placed || self.placement_scale!=ctx.pixels_per_point() || self.placement_key!=placement_key || self.placement_at.ready(Duration::from_secs(1)) {
                self.placement_at=PollClock::now();
                self.app.displays=daozai::display_layout::connected();
                // 显示器 bounds 是逻辑点，窗口命令也按逻辑点解释；两者口径一致，不能再乘像素比。
                let ppp=ctx.pixels_per_point().max(0.5);
                self.placement_scale=ppp;
                self.placement_key=placement_key;
                if let Some(display)=daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id) {
                    let bounds=daozai::display_layout::placement_bounds(display,self.app.settings.avoid_top_bar);
                    let mut origin=if self.app.settings.dock.is_side() {
                        daozai::display_layout::side_origin(bounds,self.app.settings.dock,(daozai::side_dock::SIDE_W,daozai::side_dock::SIDE_H),daozai::side_dock::SIDE_HALF_EXTENT,island_scale,offset)
                    } else {
                        daozai::display_layout::island_origin_offset(bounds,app::WIN_W,island_scale,offset)
                    };
                    // 胶囊在画布内自带 PILL_GAP 的悬浮间距；macOS 菜单栏已经占住屏幕顶边，
                    // 把窗口整体上移这段距离，胶囊视觉顶边贴住菜单栏下沿，不再留空隙。
                    if !self.app.settings.dock.is_side() && self.app.settings.island_shape==daozai::model::IslandShape::Pill {
                        if let Some((_,y))=&mut origin {
                            *y-=(app::PILL_GAP*island_scale).round() as i32;
                        }
                    }
                    if let Some((x,y))=origin {
                        let (w,h)=if self.app.settings.dock.is_side() {(daozai::side_dock::SIDE_W,daozai::side_dock::SIDE_H)} else {(app::CANVAS_W,app::WIN_H)};
                        let desired=(x as f32,y as f32,w*island_scale,h*island_scale);
                        // 位置只下发一次是不够的：显示器休眠唤醒、分辨率变化或别的窗口管理工具
                        // 都可能把窗口挪走，而窗口自身不会回到目标位置，岛体就永久停在屏幕别处
                        // （典型表现是「偶发跑到最下面」）。这里每次轮询都核对真实 frame，
                        // 偏离目标就重新摆放，用原生 frame 一次算好，避免两条窗口命令互相覆盖。
                        let actual=self.native.as_ref().and_then(|w|w.frame());
                        let placed_ok=actual.is_some_and(|(ax,ay,aw,ah)|
                            (ax-desired.0).abs()<1.0 && (ay-desired.1).abs()<1.0
                            && (aw-desired.2).abs()<1.0 && (ah-desired.3).abs()<1.0);
                        if placed_ok {
                            self.placement_retry=(None, 0);
                        } else if self.placement_retry_due(Duration::from_secs(1)) {
                            // 只下发一次是不够的：显示器休眠唤醒、分辨率切换或窗口管理器都可能
                            // 把窗口挪走，之后没有任何东西会把岛体送回顶部，表现为「偶发跑到最下面」。
                            // 每轮核对真实 frame，偏离就重新下发；两条命令由 eframe 在帧末统一执行，
                            // 不能在这里直接改 NSWindow（会在 update 中重入事件循环而卡死）。
                            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(desired.2,desired.3)));
                            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(desired.0,desired.1)));
                            let tries=self.placement_retry.1.saturating_add(1);
                            self.placement_retry=(Some(std::time::Instant::now()),tries);
                        }
                        self.win_x=x as f32;
                        let first=!self.placed;
                        self.placed=true;
                        if first {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        }
                    }
                }
                if !self.placed && self.t0.elapsed()>=Duration::from_secs(2) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                }
            }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        if !self.placed {
            if let Some(mon)=ctx.input(|i|i.viewport().monitor_size) {
                self.placed=true;self.win_x=((mon.x-app::WIN_W)/2.0).round();
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(self.win_x,0.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
        }
        #[cfg(windows)]
        {
            while let Ok(observation)=self.system_rx.try_recv(){
                let next=observation.input;
                let manual=next.is_some_and(|state|self.input_keys.as_ref().is_some_and(|keys|keys.allows(state.context)));
                if let Some(label)=self.input_state.observe(next,manual){
                    if let Some(keys)=&self.input_keys{keys.clear();}
                    if self.app.settings.system_hud{self.app.alert("键盘输入语言",label,5,false);}
                }
                let new=observation.system;
                // 切换输出设备时，系统会恢复该设备的音量；等待它稳定后再提示调节。
                if new.audio_endpoint!=self.system_state.audio_endpoint {self.volume_quiet=PollClock::now();}
                if self.system_ready && self.app.settings.system_hud {
                    for (title,body) in new.changes(&self.system_state) {
                        // 拖动音量条刚改过音量时，系统回声不再单独弹一条。
                        if title=="系统音量" && !self.volume_quiet.ready(Duration::from_millis(900)) { continue; }
                        self.app.alert(title,body,5,false);
                    }
                }
                self.system_state=new;
                self.system_ready=true;
                self.fullscreen=observation.fullscreen;
            }
            self.hidden=daozai::display_layout::hide_for_fullscreen(self.app.settings.hide_fullscreen,self.fullscreen,daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id).map(|d|d.bounds));
            // 毛玻璃：在岛体左右两侧和画布底边（都在窗口区域之外）取样，估计岛背后的明暗。
            if self.app.settings.skin.is_glass() && !self.hidden {
                let sampler=self.backdrop.get_or_insert_with(daozai::backdrop::Sampler::start);
                let ppp=ctx.pixels_per_point();
                if let Some(origin)=self.native.as_ref().and_then(|w|w.logical_origin(ppp)) {
                    let points=self.app.backdrop_points();
                    sampler.set_points(points.iter().map(|&(x,y)|(((origin.x+x)*ppp).round() as i32,((origin.y+y)*ppp).round() as i32)).collect());
                }
            } else {
                self.backdrop=None;
            }
            let wireless = self.app.wireless_active();
            if self.app.settings.bluetooth_notifications || wireless {
                if self.bt_rx.is_none() {self.bt_rx=Some(daozai::bt::spawn());}
            } else {
                self.bt_rx=None;
                self.bt.clear();
                self.bt_ready=false;
            }
            if let Some(service)=&self.bt_rx {
                service.set_airpods_active(wireless && self.app.settings.airpods_battery);
                while let Ok(found)=service.rx.try_recv(){ self.bt=found; self.bt_ready=true; }
            }
            if wireless {
                let service = self.receiver_rx.get_or_insert_with(|| {
                    let ctx = ctx.clone();
                    daozai::bt::spawn_receivers(self.app.wireless_compat_store(), move || ctx.request_repaint())
                });
                while let Ok(found) = service.rx.try_recv() { self.receivers = found; }
            } else {
                self.receiver_rx = None;
                self.receivers.clear();
            }
            let previous_pending=self.app.pending_messengers.clone();
            for event in self.messengers.poll_taskbar(ctx,&self.app.settings){match event{
                TaskbarEvent::Status(client,status)=>self.app.set_messenger_status(client,status),
                TaskbarEvent::Message(unread,target)=>{
                    if let Some(unread)=self.messengers.register_taskbar(unread,target){self.app.receive_messenger_reminder(unread);}
                }
            }}
            if let Some(rx)=&self.incoming {
                rx.taskbar_settings(&self.app.settings);
                while let Ok(event)=rx.try_recv(){match event {
                    daozai::system::Incoming::Revoked=>{self.app.settings.read_notifications=false;self.app.settings.save();},
                    daozai::system::Incoming::Status(s)=>self.app.listener_status=s,
                    daozai::system::Incoming::Message(a,id,b,target)=>{
                        let unread=match target {
                            Some(target)=>match self.messengers.track(target){
                                Ok(())=>Some(target.unread),
                                Err(OpenError::Exited)=>continue,
                                Err(_)=>None,
                            },
                            None=>None,
                        };
                        self.app.receive_notification_from(a,id,b,unread);
                    }
                }}
            }
            let poll_due=self.unread_at.ready(Duration::from_secs(1));
            if self.app.pending_messengers!=previous_pending || poll_due{
                self.clear_exited_messengers(ctx);
            }
            if !self.app.pending_messengers.is_empty(){ctx.request_repaint_after(Duration::from_secs(1));}
            let sources=messenger_foreground_sources(&self.app.pending_messengers,
                foreground_changed || self.app.pending_messengers!=previous_pending,poll_due);
            if !sources.is_empty(){
                if let Some((source,pid))=self.messengers.foreground(&sources){
                    if self.app.pending_messengers.iter().any(|u|u.viewed_by(source,pid)){
                        messenger::windows::trace(format!("岛上清除 {} 账号 {pid}（前台切换={foreground_changed}）",source.name()));
                        self.messengers.viewed_client(source,pid);
                        self.app.viewed_client(source,pid);
                    }
                }
            }
            if self.tray_opening.as_ref().is_some_and(|(unread,_)|!self.app.pending_messengers.contains(unread)){
                self.tray_opening=None;
            }
            if let Some((unread,rx))=&self.tray_opening {
                let unread=*unread;
                match rx.try_recv(){
                    Ok(Ok(opened))=>{
                        self.tray_opening=None;
                        if opened.unread!=unread && self.messengers.replace_opened(unread,opened).is_err(){
                            self.app.reveal_messenger_notice(unread);
                            self.app.messenger_unavailable(OpenError::Unavailable.message(unread.source));
                        }else{
                            if opened.unread!=unread{self.app.receive_messenger_reminder(opened.unread);}
                            if !self.confirm_messenger_open(opened.unread){
                                self.opening_messenger=Some((opened.unread,Instant::now()));
                                ctx.request_repaint_after(Duration::from_secs(4));
                            }
                        }
                    }
                    Ok(Err(error))=>{
                        self.tray_opening=None;
                        if error==OpenError::Exited{self.app.discard_unread(unread);}
                        else if unread.source.adapter().dismiss_unread{self.app.reveal_messenger_notice(unread);}
                        self.app.messenger_unavailable(error.message(unread.source));
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected)=>{
                        self.tray_opening=None;self.app.messenger_unavailable(format!("{} 暂时无法响应，请重试",unread.source.name()));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty)=>{}
                }
            }
            if let Some((unread,started))=self.opening_messenger {
                if !self.app.pending_messengers.contains(&unread){self.opening_messenger=None;}
                else if started.elapsed()>=Duration::from_secs(4){
                    self.opening_messenger=None;
                    if !self.confirm_messenger_open(unread){
                        messenger::windows::trace(format!("唤起 {} 账号 {}：等待前台超时（{}）",unread.source.name(),unread.pid,messenger::windows::describe_foreground()));
                        self.app.messenger_unavailable(format!("{}尚未切到前台，可点图标重试",unread.source.name()));
                    }
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            // 全屏应用覆盖岛体时收起（与 Windows 同一口径）。
            self.hidden=daozai::display_layout::hide_for_fullscreen(self.app.settings.hide_fullscreen,None,daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id).map(|d|d.bounds));
            // 毛玻璃：在岛体左右两侧和画布底边取样，估计岛背后的明暗。
            if self.app.settings.skin.is_glass() && !self.hidden {
                let sampler=self.backdrop.get_or_insert_with(daozai::native_mac::Backdrop::start);
                // 采样点是屏幕逻辑点（左上原点），与窗口原点同一坐标系。
                if let Some(origin)=self.native.as_ref().and_then(|w|w.logical_origin()) {
                    sampler.set_points(self.app.backdrop_points().iter().map(|&(x,y)|((origin.x+x) as f64,(origin.y+y) as f64)).collect());
                }
            } else {
                self.backdrop=None;
            }
        }
        // ---- 系统监控 / 课表 / 生活快照：与平台无关，两个平台都要消费 ----
        if let Some(service)=&self.monitor {
            while let Some(snapshot)=service.try_recv(){
                // 仪表盘六列概览与折线共用一个时间轴，按快照到达顺序入库。
                self.app.monitor_trend.push(daozai::monitor::TrendSample{
                    at: chrono::Local::now().timestamp(),
                    cpu: snapshot.cpu_percent.unwrap_or(0.0),
                    mem: snapshot.mem_percent().unwrap_or(0.0),
                    gpu: snapshot.gpu_percent.unwrap_or(0.0),
                    disk: snapshot.disk_percent.unwrap_or(0.0),
                    down: snapshot.down_bps as f32,
                    up: snapshot.up_bps as f32,
                });
                self.monitor_state=Some(snapshot);
                self.app.monitor_last=Some(snapshot);
            }
            // 阈值告警：Windows 走托盘气泡，macOS 走系统通知，声音跟随全局「提醒声音」开关。
            while let Some(text)=service.try_alert() {
                #[cfg(windows)] if let Some(tray)=&self.tray{tray.notify("岛仔 · 系统监控",&text,self.app.settings.sound);}
                #[cfg(target_os = "macos")] {let _=daozai::native_mac::notify("岛仔 · 系统监控",&text,self.app.settings.sound);}
            }
        }
        // 课表：消费后台拉取结果。成功时更新快照；失败时保留上一次成功的课表，
        // 只把错误记下来供设置页显示（离线也能看到今天的课）。
        if let Some(service)=&self.nos {
            if service.take_webdav_signal() {
                self.app.reload_webdav_config();
            }
            if let Some(result)=service.try_recv() {
                match result {
                    Ok(agenda)=>{self.app.set_nos_agenda(agenda);self.app.nos_error=None;}
                    Err(message)=>{self.app.nos_error=Some(message);}
                }
            }
            if let Some(result)=service.try_recv_life() {
                match result {
                    Ok(life)=>{self.app.set_nos_life(life);}
                    // 课表照常显示，只在生活分栏里给出「数据未更新」提示。
                    Err(message)=>{self.app.nos_life_error=Some(message);}
                }
            }
        }
        // 「测试连接」的结果回到主线程再提示（跨线程不能直接改 App）。
        if let Some(rx)=&self.nos_test_rx {
            if let Ok(message)=rx.try_recv() {
                self.app.say(message);
                self.nos_test_rx=None;
            }
        }
        if let Some(rx)=&self.nos_life_write_rx {
            if let Ok(result)=rx.try_recv() {
                self.nos_life_write_rx=None;
                match result {
                    Ok(message)=>{
                        self.app.say(message);
                        self.app.life_edit_error=None;
                        self.nos=None; // 下一帧重建服务，立即重拉生活快照
                    }
                    Err(message)=>{
                        self.app.life_edit_error=Some(message.clone());
                        self.app.say(format!("保存失败：{message}"));
                    }
                }
            }
        }

        // 多机同步：后台线程只推快照，界面与服务层都只读 `app.sync`。
        if let Some(service)=&self.sync {
            while let Some(snapshot)=service.try_recv() {
                self.app.sync=snapshot;
            }
        }
        // 被别的设备接手：立刻停掉本机出声，并提示一句谁接走了。
        if self.app.sync.music_lost {
            self.app.sync.music_lost=false;
            let who=self.app.sync.music_remote.as_ref()
                .map(|remote| if remote.device_name.is_empty(){remote.device.clone()}else{remote.device_name.clone()})
                .unwrap_or_else(||"另一台设备".into());
            if let Some(source)=self.app.pause_local_music() {
                if self.media_control.is_none(){self.media_control=smtc::ControlWorker::start(ctx.clone());}
                if let Some(worker)=&self.media_control{let _=worker.submit(smtc::Transport::Pause,source);}
            }
            self.app.say(format!("{who} 接手播放，本机已暂停"));
        }
        if let Some(rx)=&self.sync_test_rx {
            if let Ok(message)=rx.try_recv() {
                self.app.say(message);
                self.sync_test_rx=None;
            }
        }
        if let Some(rx)=&self.sync_forget_rx {
            if let Ok((ok,message))=rx.try_recv() {
                self.app.say(message);
                self.sync_forget_rx=None;
                if ok {
                    // 重建同步服务：立即重新 hello，设备列表马上少一台。
                    self.sync=None;
                    self.app.sync.error=None;
                }
            }
        }
        // 待办对账：UI 线程独占 todo.txt，先采纳远端，再把本地差异推进 outbox。
        if self.app.settings.sync_enabled && self.sync_pump.ready(Duration::from_millis(500)) {
            self.sync_pump=PollClock::now();
            if let Ok(mut presence)=self.presence.lock() {
                *presence=self.app.presence_out();
            }
            daozai::sync_map::pump(&mut self.app);
        }
        if let Some((message,rx))=&self.seek_rx {
            if let Some(success)=match rx.try_recv(){Ok(success)=>Some(success),Err(std::sync::mpsc::TryRecvError::Disconnected)=>Some(false),Err(_)=>None}{
                let message=*message;
                self.seek_rx=None;
                if !success{self.app.say(message);}
            }
        }
        // ---- 本机 NOS Web 独立服务：随岛仔启动 / 启动回执 / 周期探测 ----
        if !self.nos_server_auto_done {
            self.nos_server_auto_done = true;
            if self.app.settings.nos_server_enabled && self.app.settings.nos_server_auto_start {
                let cfg = self.app.nos_server_config();
                if cfg.validate().is_ok() {
                    if daozai::nos_server::port_open(cfg.host(), cfg.port) {
                        self.app.say("检测到 NOS Web 已在运行，直接连接");
                    } else {
                        self.nos_server_start(ctx);
                    }
                }
            }
        }
        if let Some(rx) = &self.nos_server_ready_rx {
            if let Ok(result) = rx.try_recv() {
                match result {
                    Ok(message) => {
                        self.app.nos_server_note=Some(message.clone());
                        self.app.say(message);
                        // 等价于 Cmd::NosReconfigure：下一帧用对齐后的本地地址重建拉取线程。
                        self.nos=None;
                        self.app.nos_error=None;
                        self.app.nos_events.clear();self.app.nos_breaks.clear();
                        self.app.nos_todos.clear();self.app.nos_matters.clear();
                        self.app.nos_life=None;self.app.nos_life_error=None;
                        self.app.nos_agenda=None;
                    }
                    Err(message) => {
                        self.app.nos_server_note=Some(message.clone());
                        self.app.say(message);
                    }
                }
                self.nos_server_ready_rx=None;
            }
        }
        let nos_server_exited=self.nos_server.as_mut().is_some_and(|server|!server.alive());
        if nos_server_exited {
            self.app.nos_server_note=Some("服务进程已退出，请查看日志".into());
            self.app.say("NOS Web 服务进程已退出，详情见日志");
            self.nos_server=None;
            self.app.nos_server_status=daozai::nos_server::Status::default();
        }
        if self.app.settings.nos_server_enabled {
            if self.nos_server_at.ready(Duration::from_secs(4)) {
                self.nos_server_at=PollClock::now();
                if self.nos_server_probe_rx.is_none() {
                    let cfg=self.app.nos_server_config();
                    let pid=self.nos_server.as_ref().map(|server|server.pid);
                    let (tx,rx)=std::sync::mpsc::channel::<daozai::nos_server::Status>();
                    let probe_ctx=ctx.clone();
                    let spawned=daozai::resources::ASYNC.spawn(move||{
                        let status=daozai::nos_server::probe(&cfg,pid);
                        let _=tx.send(status);
                        probe_ctx.request_repaint();
                    });
                    if spawned.is_some() {self.nos_server_probe_rx=Some(rx);}
                }
            }
            if let Some(rx)=&self.nos_server_probe_rx {
                match rx.try_recv() {
                    Ok(status)=>{self.app.nos_server_status=status;self.nos_server_probe_rx=None;}
                    Err(std::sync::mpsc::TryRecvError::Disconnected)=>{self.nos_server_probe_rx=None;}
                    Err(std::sync::mpsc::TryRecvError::Empty)=>{}
                }
            }
        } else {
            self.app.nos_server_status=daozai::nos_server::Status::default();
            self.nos_server_probe_rx=None;
        }
        let env = self.env(ctx);
        self.reconcile_modules(ctx);
        // v0.5.5 邮件：开关 / 间隔 / 账号清单变了就重新对齐收信线程，再把事件交给界面。
        // 每帧只比较不复制，确有变化时才复制账号清单。
        if let Some(mail)=&self.mail {
            let (mail_enabled,mail_interval)=(self.app.mail_active(),self.app.settings.mail_interval);
            if !self.mail_sig.as_ref().is_some_and(|known|(known.0,known.1)==(mail_enabled,mail_interval) && known.2.as_slice()==self.app.mail_accounts()){
                let sig=(mail_enabled,mail_interval,self.app.mail_accounts().to_vec());
                let accounts:&[daozai::mail::Account]=if sig.0{ &sig.2 }else{ &[] };
                mail.sync(accounts,sig.1);
                self.mail_sig=Some(sig);
            }
            while let Some(ev)=mail.try_recv(){self.app.mail_event(ev);}
        }
        // 日程连接或自动同步开关变化时下发给工作线程。
        // 录制/截图演示用的是假账号，别让真服务去连（会立刻失败、把状态改成红色）。
        #[cfg(feature="record")]
        let cal_demo=std::env::var("DAOZAI_CAL_DEMO").is_ok();
        #[cfg(not(feature="record"))]
        let cal_demo=false;
        if let Some(service)=&self.cal {
            let auto_sync=self.app.settings.calendar_auto_sync;
            let cal_same=self.cal_sig.as_ref().is_some_and(|(known,known_sync)|*known_sync==auto_sync && if cal_demo{known.is_empty()}else{self.app.calendar_configs_match(known)});
            if !cal_same{
                let cal=if cal_demo{Vec::new()}else{self.app.calendar_configs()};
                service.configure(cal.clone(),auto_sync);
                self.cal_sig=Some((cal,auto_sync));
            }
            while let Some(ev)=service.try_recv(){self.app.calendar_event(ev);}
        }
        #[cfg(feature="record")] let quota_demo=std::env::var("DAOZAI_QUOTA_DEMO").is_ok();
        #[cfg(not(feature="record"))] let quota_demo=false;
        if !quota_demo {
            let (active,config)=(self.app.quota_active(),self.app.quota_config());
            if !self.quota_sig.as_ref().is_some_and(|known|quota_sig_matches(known,active,config)) || self.quota_at.ready(Duration::from_secs(180)){
                let sig=quota_sig(active,config);
                let accounts:Vec<_>=sig.1.iter().filter(|a|sig.0 && a.enabled).cloned().collect();
                if self.quota.refresh(accounts.clone()){self.app.quota_pending(&accounts);self.quota_sig=Some(sig);self.quota_at=PollClock::now();}
            }
            while let Some(ev)=self.quota.try_recv(self.app.quota_config()){self.app.quota_event(ev);}
        }
        let mut out = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                // 左右停靠时画布是竖向的 SIDE_W × SIDE_H。
                let size=if self.app.settings.dock.is_side() {egui::vec2(daozai::side_dock::SIDE_W,daozai::side_dock::SIDE_H)} else {egui::vec2(app::WIN_W,app::WIN_H)};
                let win = egui::Rect::from_min_size(ui.max_rect().min,size);
                out = Some(self.app.frame(ui, win, &env));
            });
        let Some(out) = out else { return };

        #[cfg(windows)]
        if let Some(native) = &mut self.native {
            let r = |r: egui::Rect| (r.left(), r.top(), r.width(), r.height());
            // 保留主窗口的事件循环，避免全屏隐藏后设置窗口无法关闭或重新打开。
            let region=if self.hidden {(0.0,0.0,0.0,0.0)} else {r(out.region)};
            let hit=if self.hidden {(0.0,0.0,0.0,0.0)} else {r(out.hit)};
            native.update(region, hit, if self.hidden{None}else{out.notice_hit.map(r)},if self.hidden{None}else{out.file_drop_zone.map(r)},if self.hidden{None}else{out.glass.as_deref()},ctx.pixels_per_point(), out.editing, !self.hidden && out.expanded);
        }
        #[cfg(target_os = "macos")]
        {
            // 透明画布比岛体大一圈：只在命中区接收鼠标，其余区域让点击直达下层应用。
            let inside = env.cursor.is_some_and(|p| {
                out.hit.contains(p)
                    || out.notice_hit.is_some_and(|r| r.contains(p))
                    || out.file_drop_zone.is_some_and(|r| r.contains(p))
                    // 展开后整块岛体（含阴影外沿）都算命中；否则输入框边缘可能被当成穿透区。
                    || (out.expanded && out.region.contains(p))
            });
            if let Some(native)=&mut self.native {
                native.set_passthrough(!inside);
                // LSUIElement 应用点击后不一定自动成为键盘窗口；点击岛体时显式激活，
                // 保证随后点进输入框能直接打字。
                if inside && ctx.input(|i| i.pointer.any_pressed()) {
                    native.activate();
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(!inside));
        }
        for cmd in out.cmds {
            match cmd {
                Cmd::Media(t) => {
                    // WebDAV 曲库由岛仔自己出声，控制指令先交给它；没在放才走系统播放器。
                    if self.app.local_transport(&t) {
                        ctx.request_repaint();
                        continue;
                    }
                    self.media_fast_until=Some(Instant::now()+Duration::from_secs(3));self.media_enabled.set_interval(smtc::POLL_FAST);
                    let source=self.media.lock().map(|media|media.source.clone()).unwrap_or_default();
                    let message=if source.eq_ignore_ascii_case("cloudmusic.exe"){"网易云暂未适配进度跳转，请在客户端调整"}
                        else if source.eq_ignore_ascii_case("bodian_pc.exe"){"波点音乐暂未适配进度跳转，请在客户端调整"}
                        else if source.eq_ignore_ascii_case("kwmusic.exe"){"酷我音乐暂未适配进度跳转，请在客户端调整"}
                        else{"播放器未完成跳转，请打开客户端后重试"};
                    if self.media_control.is_none(){self.media_control=smtc::ControlWorker::start(ctx.clone());}
                    match self.media_control.as_ref().ok_or(()).and_then(|worker|worker.submit(t,source)){
                        Ok(Some(rx))=>self.seek_rx=Some((message,rx)),Ok(None)=>{},Err(())=>self.app.say("播放器正在响应，请稍后重试"),
                    }
                }
                Cmd::WebdavPlay => {
                    // 在本机起播就等于要在这里出声：先抢播放权，对方随即暂停。
                    if let Some(service)=&self.sync { service.request_claim(); }
                    self.app.webdav_play_queue(&ctx);
                    ctx.request_repaint();
                }
                Cmd::WebdavPlayIndex(index) => {
                    self.app.webdav_play_index(index, &ctx);
                    ctx.request_repaint();
                }
                Cmd::MusicClaim => {
                    if let Some(service)=&self.sync { service.request_claim(); }
                }
                Cmd::MusicTakeover{url,track,position} => {
                    if let Some(service)=&self.sync { service.request_claim(); }
                    self.app.webdav_takeover(&url,&track,position,&ctx);
                    ctx.request_repaint();
                }
                Cmd::WebdavToggleShuffle => {
                    self.app.webdav_toggle_shuffle();
                    ctx.request_repaint();
                }
                Cmd::WebdavPlayMode { shuffle } => {
                    // 起播就等于本机出声：先抢播放权，再按指定顺序从第一首开始。
                    if let Some(service) = &self.sync { service.request_claim(); }
                    self.app.webdav_set_shuffle(shuffle);
                    self.app.webdav_play_queue(&ctx);
                    ctx.request_repaint();
                }
                Cmd::WebdavStop => {
                    self.app.webdav_stop();
                    self.app.say("已终止播放");
                    ctx.request_repaint();
                }
                Cmd::MusicVolume(command,source)=>{
                    if self.app.local_transport(&command) {
                        ctx.request_repaint();
                        continue;
                    }
                    self.media_fast_until=Some(Instant::now()+Duration::from_secs(3));self.media_enabled.set_interval(smtc::POLL_FAST);
                    if self.media_control.is_none(){self.media_control=smtc::ControlWorker::start(ctx.clone());}
                    match self.media_control.as_ref().ok_or(()).and_then(|worker|worker.submit(command,source.clone())){
                        Ok(Some(rx))=>self.music_volume_rx=Some((source,rx)),
                        _=>self.app.say("音乐应用音量暂不可调，请稍后重试"),
                    }
                }
                Cmd::ViewMessenger(unread)=>{
                    #[cfg(windows)] {
                        let was_pending=self.app.pending_messengers.contains(&unread);
                        self.clear_exited_messengers(ctx);
                        if !self.app.pending_messengers.contains(&unread){
                            if was_pending{self.app.messenger_unavailable(OpenError::Exited.message(unread.source));}
                            continue;
                        }
                        if self.tray_opening.is_some(){self.app.messenger_unavailable(OpenError::Busy.message(unread.source));ctx.request_repaint();continue;}
                        match self.messengers.request(unread,&self.app.settings).start(ctx.clone()){
                            Ok(rx)=>{self.opening_messenger=None;self.tray_opening=Some((unread,rx));}
                            Err(error)=>{
                                if error==OpenError::Unidentified{self.app.reveal_messenger_notice(unread);}
                                self.app.messenger_unavailable(error.message(unread.source));ctx.request_repaint();
                            }
                        }
                    }
                }
                Cmd::RestartApp=>{
                    // 先拉起新进程（它会等本进程退出），再像托盘「退出」一样摘图标后结束。
                    if diagnostics::spawn_replacement(){
                        self.app.save_window_before_exit();
                        #[cfg(windows)] if let Some(tray)=&self.tray {tray.exit_process();}
                        std::process::exit(0);
                    }else{self.app.say("无法重新启动岛仔，请从托盘退出后手动打开");}
                }
                Cmd::Open(p) => {if let Err(e)=open_path(&p){self.app.say(e);}},
                Cmd::OpenUrl(url)=>{
                    if let Some(url)=daozai::mail::web_url(&url) {
                        if let Err(error)=open_path(std::path::Path::new(&url)){self.app.say(error);}
                    }
                },
                Cmd::CalendarImport=>{
                    #[cfg(windows)] match daozai::system::pick_files_for("选择要导入的日历文件（.ics）",true){
                        Ok(files)=>if !files.is_empty(){
                            let read:Vec<(String,String)>=files.iter().map(|path|{
                                let name=path.file_name().map(|n|n.to_string_lossy().to_string()).unwrap_or_default();
                                let text=std::fs::read(path).ok().filter(|raw|raw.len()<=20*1024*1024).map(|raw|String::from_utf8_lossy(&raw).into_owned()).unwrap_or_default();
                                (name,text)
                            }).collect();
                            let note=self.app.import_ics(&read);self.app.say(note);
                        },
                        Err(e)=>self.app.say(format!("无法选择文件：{}",e.code())),
                    }
                    #[cfg(target_os = "macos")] match daozai::native_mac::pick_files_for("选择要导入的日历文件（.ics）",true){
                        Ok(files)=>if !files.is_empty(){
                            let read:Vec<(String,String)>=files.iter().map(|path|{
                                let name=path.file_name().map(|n|n.to_string_lossy().to_string()).unwrap_or_default();
                                let text=std::fs::read(path).ok().filter(|raw|raw.len()<=20*1024*1024).map(|raw|String::from_utf8_lossy(&raw).into_owned()).unwrap_or_default();
                                (name,text)
                            }).collect();
                            let note=self.app.import_ics(&read);self.app.say(note);
                        },
                        Err(e)=>self.app.say(e),
                    }
                },
                Cmd::AddFiles=>{
                    #[cfg(windows)] match daozai::system::pick_files(){Ok(files)=>if !files.is_empty(){self.app.on_drop(files);self.app.show_page(3);},Err(e)=>self.app.say(format!("无法选择文件：{}",e.code()))}
                    #[cfg(target_os = "macos")] match daozai::native_mac::pick_files(true){Ok(files)=>if !files.is_empty(){self.app.on_drop(files);self.app.show_page(3);},Err(e)=>self.app.say(e)}
                },
                Cmd::DragFile(p)=>{
                    #[cfg(windows)] if let Err(e)=daozai::system::drag_file(&p){self.app.say(format!("无法拖出文件：{}",e.code()));}
                    #[cfg(target_os = "macos")] if let Err(e)=daozai::native_mac::drag_file(&p){self.app.say(e);}
                    ctx.input_mut(|i| i.pointer=Default::default());
                },
                Cmd::DisconnectNotifications=>{#[cfg(windows)]{self.incoming=None;self.app.settings.read_notifications=false;self.app.settings.save();self.app.listener_status="已断开，不再读取 Windows 通知".into();}},
                Cmd::Reveal(p)=>{
                    #[cfg(windows)] {let _=daozai::child_process::spawn(std::process::Command::new("explorer.exe").arg(format!("/select,{}",p.display())));}
                    #[cfg(target_os = "macos")] if let Err(error)=daozai::native_mac::reveal(&p) {self.app.say(error);}
                },
                Cmd::QuotaChooseFile=>{
                    #[cfg(windows)] match daozai::system::pick_files_for("选择 AI 账号的登录 JSON 文件",false){Ok(files)=>if let Some(path)=files.into_iter().next(){self.app.quota_set_source(path);},Err(_)=>self.app.say("无法选择登录文件")}
                    #[cfg(target_os = "macos")] match daozai::native_mac::pick_files_for("选择 AI 账号的登录 JSON 文件",false){Ok(files)=>if let Some(path)=files.into_iter().next(){self.app.quota_set_source(path);},Err(e)=>self.app.say(e)}
                },
                Cmd::QuotaRefresh=>{
                    if self.quota_at.ready(Duration::from_secs(15)) {
                        let (active,config)=(self.app.quota_active(),self.app.quota_config());let accounts:Vec<_>=config.accounts.iter().filter(|a|active && a.enabled).cloned().collect();
                        if self.quota.refresh(accounts.clone()){self.app.quota_pending(&accounts);self.quota_at=PollClock::now();}
                    }else{self.app.say("请稍后再刷新");}
                },
                Cmd::QuotaConnected=>{self.quota_sig=None;},
                Cmd::ToggleAutostart=>{
                    #[cfg(windows)] {let want=!self.autostart;match daozai::tray::set_autostart(want){Ok(())=>self.autostart=want,Err(e)=>self.app.say(e)}}
                    #[cfg(target_os = "macos")] {let want=!self.autostart;match daozai::native_mac::set_autostart(want){Ok(())=>{self.autostart=want;self.app.say(if want{"已设为登录时启动"}else{"已取消登录时启动"});},Err(e)=>self.app.say(e)}}
                },
                Cmd::SetVolume(v)=>{
                    #[cfg(windows)] daozai::system::set_volume(v);
                    #[cfg(target_os = "macos")] daozai::native_mac::set_volume(v);
                    self.volume_quiet=PollClock::now();
                },
                Cmd::ToggleMute=>{
                    #[cfg(windows)] daozai::system::toggle_mute();
                    #[cfg(target_os = "macos")] {daozai::native_mac::toggle_mute();}
                    self.volume_quiet=PollClock::now();
                },
                Cmd::Copy(text)=>{ctx.copy_text(text);self.app.say("已复制");},
                Cmd::Notify(title,body,sound)=>{
                    #[cfg(windows)] {
                        if sound==app::NotificationSound::Health {daozai::tray::play_health_sound();}
                        if let Some(tray)=&self.tray {tray.notify(&title,&body,sound==app::NotificationSound::System);}
                    }
                    #[cfg(target_os = "macos")] {let _=daozai::native_mac::notify(&title,&body,sound!=app::NotificationSound::Silent);}
                },
                cmd @ (Cmd::RequestNotifications|Cmd::RequestQqNotifications)=>{
                    #[cfg(windows)] {self.app.settings.qq_only=matches!(cmd,Cmd::RequestQqNotifications);self.app.settings.read_notifications=true;self.app.settings.save();self.incoming=None;match daozai::system::connect_with_settings(ctx.clone(),&self.app.settings){Ok(rx)=>{self.incoming=Some(rx);self.app.listener_status="正在请求 Windows 通知权限…".into();},Err(e)=>self.app.listener_status=format!("Windows 未允许读取通知：{}。需要相应的系统权限或应用身份。",e.code())}}
                },
                // 模块关闭时设置项已置灰；万一仍有命令到达，只提示，不为它临时启动服务。
                Cmd::MailSync=>if let Some(mail)=&self.mail {
                    let enabled=self.app.mail_active();
                    let accounts=if enabled{self.app.mail_accounts().to_vec()}else{Vec::new()};
                    mail.sync(&accounts,self.app.settings.mail_interval);
                    self.mail_sig=Some((enabled,self.app.settings.mail_interval,self.app.mail_accounts().to_vec()));
                },
                Cmd::MailTest(account,password)=>match &self.mail {Some(mail)=>mail.test(account,password),None=>self.app.say(MODULE_OFF)},
                Cmd::MailManage(request)=>match &self.mail {Some(mail)=>mail.manage(request),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarTest(cfg,password)=>match &self.cal {Some(cal)=>cal.test(cfg,password),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarSync=>match &self.cal {Some(cal)=>cal.sync_now(),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarMonth(month)=>if let Some(cal)=&self.cal {cal.view_month(month);},
                Cmd::CalendarForget=>{
                    if let Err(error)=daozai::calendar::forget_config(){self.app.say(&error);continue;}
                    if let Some(old)=self.app.forget_calendar(){daozai::calendar::secrets::delete(&old);}
                    if let Some(cal)=&self.cal {
                        let configs=self.app.calendar_configs();
                        cal.configure(configs.clone(),self.app.settings.calendar_auto_sync);
                        self.cal_sig=Some((configs,self.app.settings.calendar_auto_sync));
                    }
                },
                Cmd::Focus => ctx.send_viewport_cmd(egui::ViewportCommand::Focus),
                Cmd::MonitorReconfigure => {
                    // 配置已由设置页写盘；这里只让旧服务退出，下一帧 reconcile_modules 用新配置重建。
                    self.monitor=None;
                    self.monitor_state=None;
                },
                Cmd::NosReconfigure => {
                    // 配置已由设置页写盘；这里只让旧服务退出，下一帧 reconcile_modules 用新配置重建。
                    self.nos=None;
                    self.app.nos_error=None;
                    self.app.nos_events.clear();self.app.nos_breaks.clear();
                    self.app.nos_todos.clear();self.app.nos_matters.clear();
                    self.app.nos_life=None;self.app.nos_life_error=None;
                    self.app.nos_agenda=None;
                },
                Cmd::NosRefresh => {
                    // 立即重拉：重启服务并清掉旧数据。
                    self.nos=None;
                    self.app.nos_error=None;
                    self.app.nos_events.clear();self.app.nos_breaks.clear();
                    self.app.nos_todos.clear();self.app.nos_matters.clear();
                    self.app.nos_life=None;self.app.nos_life_error=None;
                    self.app.nos_agenda=None;
                },
                Cmd::NosLifeWrite(write) => {
                    // 写操作在后台线程做；成功了下一帧重建 NOS 服务，
                    // 让事项 / 宠物 / 资产快照立刻反映刚才的修改。
                    let ctx=ctx.clone();
                    let cfg=self.app.nos_config();
                    let (tx,rx)=std::sync::mpsc::channel::<Result<String,String>>();
                    std::thread::Builder::new().name("daozai-nos-write".into()).spawn(move||{
                        let agent=daozai::nos_life::http_agent();
                        let result=daozai::nos_life::apply(&agent,&cfg.base_url,&cfg.token,&write);
                        let _=tx.send(result);
                        ctx.request_repaint();
                    });
                    self.nos_life_write_rx=Some(rx);
                },
                Cmd::NosTest(base_url, token) => {
                    // 测试连接在后台线程里做，避免阻塞界面；结果经通道回到主线程再提示。
                    let ctx=ctx.clone();
                    let (tx,rx)=std::sync::mpsc::channel::<String>();
                    std::thread::Builder::new().name("daozai-nos-test".into()).spawn(move||{
                        let agent=daozai::nos::http_agent();
                        let message=match daozai::nos::test_connection(&agent,&base_url,&token) {
                            Ok(text)=>format!("连接成功 · {text}"),
                            Err(error)=>format!("连接失败：{error}"),
                        };
                        let _=tx.send(message);
                        ctx.request_repaint();
                    });
                    self.nos_test_rx=Some(rx);
                },
                Cmd::NosServerStart => self.nos_server_start(ctx),
                Cmd::NosServerStop => self.nos_server_stop(),
                Cmd::NosServerRestart => {
                    self.nos_server=None;
                    self.nos_server_ready_rx=None;
                    self.nos_server_start(ctx);
                },
                Cmd::NosServerDetect => {
                    if let Some(dir)=daozai::nos_server::detect_work_dir() {
                        self.app.settings.nos_server_dir=dir.to_string_lossy().into_owned();
                        self.app.settings.save();
                        self.app.say(format!("已找到 NOS Web 目录：{}",self.app.settings.nos_server_dir));
                    } else {
                        self.app.say("没找到 NOS Web 目录，请手动填写 web 目录的绝对路径，或设置环境变量 NOS_WEB_DIR");
                    }
                },
                Cmd::NosServerOpenWeb => {
                    let url=self.app.nos_server_config().base_url();
                    if let Err(error)=open_path(std::path::Path::new(&url)){self.app.say(error);}
                },
                Cmd::NosServerOpenLog => {
                    let cfg=self.app.nos_server_config();
                    let path=cfg.log_path();
                    if !path.is_file() {
                        let _=std::fs::create_dir_all(&cfg.log_dir);
                        let _=std::fs::write(&path,b"");
                    }
                    if let Err(error)=open_path(&path){self.app.say(error);}
                },
                Cmd::SyncReconfigure => {
                    // 配置已由设置页写盘；只让旧服务退出，下一帧按新配置重建。
                    self.sync=None;
                    self.app.sync.connected=false;
                    self.app.sync.error=None;
                },
                Cmd::SyncNow => {
                    self.sync=None;
                    self.app.sync.error=None;
                },
                Cmd::SyncForgetDevice(id) => {
                    let cfg=self.app.sync_config();
                    let name=self.app.sync.devices.iter()
                        .find(|device|device.id==id)
                        .map(|device|device.name.clone())
                        .unwrap_or_else(||id.clone());
                    let ctx=ctx.clone();
                    let (tx,rx)=std::sync::mpsc::channel::<(bool,String)>();
                    std::thread::Builder::new().name("daozai-sync-forget".into()).spawn(move||{
                        let (ok,message)=match daozai::sync::delete_device(&cfg,&id) {
                            Ok(())=>(true,format!("已删除设备「{name}」")),
                            Err(error)=>(false,format!("删除设备失败：{error}")),
                        };
                        let _=tx.send((ok,message));
                        ctx.request_repaint();
                    }).ok();
                    self.sync_forget_rx=Some(rx);
                },
                Cmd::SyncTest(base_url, token) => {
                    let ctx=ctx.clone();
                    let (tx,rx)=std::sync::mpsc::channel::<String>();
                    std::thread::Builder::new().name("daozai-sync-test".into()).spawn(move||{
                        let message=match daozai::sync::test_connection(&base_url,&token) {
                            Ok(text)=>text,
                            Err(error)=>format!("连接失败：{error}"),
                        };
                        let _=tx.send(message);
                        ctx.request_repaint();
                    }).ok();
                    self.sync_test_rx=Some(rx);
                },
            }
        }


        #[cfg(any(windows, target_os = "macos"))] let autostart = self.autostart;
        #[cfg(not(any(windows, target_os = "macos")))] let autostart = false;
        self.app.settings_ui(ctx, autostart);
        self.app.monitor_window(ctx, &env);
        self.app.remote_monitor_window(ctx);
        self.app.mail_reader_ui(ctx);
        #[cfg(windows)] let repaint_after=if self.hidden{Duration::from_secs(1)}else{out.repaint_after};
        #[cfg(not(windows))] let repaint_after=out.repaint_after;
        schedule_repaint(ctx,repaint_after);
    }
}

// ---------------- 额度线程对齐 ----------------

/// 额度线程只关心总开关和账号身份；别名、置顶只影响显示，改了不重新查询。
/// `enabled` 是生效的开关：AI 额度模块开启且额度设置里打开。
fn quota_sig(enabled:bool,config:&daozai::quota::Config)->(bool,Vec<daozai::quota::Account>){
    (enabled,config.accounts.iter().cloned().map(|mut a|{a.alias.clear();a.pinned=false;a}).collect())
}

/// 与 `quota_sig(enabled,config)==*known` 等价，但每帧调用时不复制账号。
fn quota_sig_matches(known:&(bool,Vec<daozai::quota::Account>),enabled:bool,config:&daozai::quota::Config)->bool{
    known.0==enabled && known.1.len()==config.accounts.len() && known.1.iter().zip(&config.accounts).all(|(known,current)|{
        // 不用 `..`：账号新增字段时这里会编译失败，提醒决定新字段是否需要重新查询。
        let daozai::quota::Account{id,provider,alias:_,source,slot,enabled,pinned:_}=current;
        known.id==*id && known.provider==*provider && known.source==*source && known.slot==*slot && known.enabled==*enabled
    })
}

#[cfg(windows)]
fn messenger_foreground_sources(pending:&[app::Unread],changed:bool,poll_due:bool)->Vec<app::Messenger>{
    let mut sources=Vec::new();
    if changed || poll_due{
        for unread in pending{
            // 前台事件可能早于窗口恢复。只定期复查有明确归属的任务栏提醒。
            if !changed && (unread.pid==0 || unread.source.adapter().capture!=messenger::Capture::Taskbar){continue;}
            if !sources.contains(&unread.source){sources.push(unread.source);}
        }
    }
    sources
}

#[cfg(all(test,windows))]
mod messenger_foreground_tests {
    use super::*;
    use app::{Messenger,Unread};

    #[test]
    fn restored_taskbar_clients_get_rechecked_without_another_foreground_event(){
        let pending=[
            Unread{source:Messenger::Feishu,pid:21,window:42},
            Unread::of(Messenger::DingTalk),
            Unread{source:Messenger::Wechat,pid:22,window:43},
            Unread{source:Messenger::Qq,pid:23,window:44},
            Unread{source:Messenger::Feishu,pid:24,window:45},
        ];
        assert_eq!(messenger_foreground_sources(&pending,true,false),[Messenger::Feishu,Messenger::DingTalk,Messenger::Wechat,Messenger::Qq]);
        assert!(messenger_foreground_sources(&pending,false,false).is_empty());
        assert_eq!(messenger_foreground_sources(&pending,false,true),[Messenger::Feishu,Messenger::Wechat]);
    }
}

#[cfg(test)]
mod quota_sig_tests {
    use super::*;
    use daozai::quota::{Account,Config};

    fn account(id:&str)->Account{
        Account{id:id.into(),provider:daozai::quota::Provider::Claude,alias:"工作".into(),source:"a.json".into(),slot:None,enabled:true,pinned:false}
    }

    #[test]
    fn matching_without_copy_agrees_with_the_copied_signature(){
        let config=Config{accounts:vec![account("a"),account("b")],..Default::default()};
        let known=quota_sig(true,&config);
        assert!(quota_sig_matches(&known,true,&config));
        let mut display_only=config.clone();display_only.accounts[0].alias="改名".into();display_only.accounts[1].pinned=true;
        assert!(quota_sig_matches(&known,true,&display_only),"改别名、置顶不应重新查询");
        assert_eq!(quota_sig(true,&display_only),known);
        let changes:[fn(&mut Config);6]=[
            |c|c.enabled=false,
            |c|c.accounts[1].enabled=false,
            |c|c.accounts[0].source="b.json".into(),
            |c|c.accounts[0].slot=Some("org".into()),
            |c|{c.accounts.pop();},
            |c|c.accounts.swap(0,1),
        ];
        for change in changes {
            let mut changed=config.clone();change(&mut changed);
            assert!(!quota_sig_matches(&known,changed.enabled,&changed));
            assert_ne!(quota_sig(changed.enabled,&changed),known,"两种判断必须一致");
        }
        assert!(!quota_sig_matches(&known,false,&config),"关闭 AI 额度模块后应停止查询");
    }
}

// ---------------- 系统信息 ----------------

fn schedule_repaint(ctx:&egui::Context,interval:Duration){
    // egui 会预减一帧；本程序自行调度刷新，补回后才能保持实际的等待间隔。
    let predicted=ctx.input(|i|Duration::from_secs_f32(i.predicted_dt));
    ctx.request_repaint_after(interval.saturating_add(predicted));
}

#[cfg(test)]
mod repaint_tests {
    use super::*;

    fn scheduled_delay(interval:Duration,immediate:bool)->Duration{
        let ctx=egui::Context::default();
        let mut delay=Duration::ZERO;
        for frame in 0..4 {
            let output=ctx.run(egui::RawInput{time:Some(frame as f64),predicted_dt:1.0/60.0,..Default::default()},|ctx|{
                if immediate{ctx.request_repaint();}
                schedule_repaint(ctx,interval);
            });
            delay=output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        delay
    }

    #[test]
    fn background_repaint_keeps_the_requested_frame_interval(){
        for fps in [60.0,30.0,20.0,10.0,1.0] {
            let interval=Duration::from_secs_f64(1.0/fps);
            let actual=scheduled_delay(interval,false);
            assert!(actual.abs_diff(interval)<Duration::from_micros(1),"目标 {fps} 帧不应被提前唤醒：{actual:?}");
        }
    }

    #[test]
    fn interaction_and_service_events_still_repaint_immediately(){
        assert_eq!(scheduled_delay(Duration::from_secs(1),true),Duration::ZERO);
    }
}

#[cfg(windows)]
fn local_now() -> (String, String, String) {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    let wd = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
    (
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond),
        format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
        format!("{}月{}日 {}", st.wMonth, st.wDay, wd[(st.wDayOfWeek as usize).min(6)]),
    )
}

#[cfg(target_os = "macos")]
fn local_now() -> (String, String, String) {
    use chrono::Datelike;
    let now = chrono::Local::now();
    let wd = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
    (now.format("%H:%M:%S").to_string(), now.format("%Y-%m-%d").to_string(),
     format!("{}月{}日 {}", now.month(), now.day(), wd[now.weekday().num_days_from_sunday() as usize]))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn local_now() -> (String, String, String) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    (format!("{h:02}:{m:02}:{s:02}"), "1970-01-01".into(), "1月1日 周四".into())
}

#[cfg(windows)]
fn read_power() -> (Option<u8>, bool) {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut st = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut st) }.is_ok() {
        let pct = if st.BatteryLifePercent == 255 { None } else { Some(st.BatteryLifePercent) };
        (pct, st.ACLineStatus == 1)
    } else {
        (None, false)
    }
}

#[cfg(target_os = "macos")]
fn read_power() -> (Option<u8>, bool) {
    use std::process::Command;
    let Ok(output) = Command::new("pmset").args(["-g", "batt"]).output() else { return (None, true) };
    let text = String::from_utf8_lossy(&output.stdout);
    // 台式机没有电池行：保持 None，界面才不会显示成 0%。
    let percent = text.split_whitespace()
        .find_map(|word| word.strip_suffix('%'))
        .and_then(|value| value.parse::<u32>().ok())
        .map(|value| value.min(100) as u8);
    let charging = text.contains("charging") || text.contains("fully charged") || text.contains("AC Power");
    (percent, charging)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read_power() -> (Option<u8>, bool) {
    (None, true)
}

#[cfg(windows)]
fn cursor_logical(ppp: f32) -> Option<(f32, f32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x as f32 / ppp, p.y as f32 / ppp))
}

#[cfg(target_os = "macos")]
fn cursor_logical(_ppp: f32) -> Option<(f32, f32)> {
    use core_graphics::event::CGEvent;
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
    let event = CGEvent::new(source).ok()?;
    let point = event.location();
    Some((point.x as f32, point.y as f32))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn cursor_logical(_ppp: f32) -> Option<(f32, f32)> {
    None
}

#[cfg(windows)]
fn open_path(p: &std::path::Path)->Result<(),String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW,SHOpenWithDialog,SHELLEXECUTEINFOW,OPENASINFO,SEE_MASK_FLAG_NO_UI,OAIF_EXEC};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let mut wide: Vec<u16> = p.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut info=SHELLEXECUTEINFOW{cbSize:std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,fMask:SEE_MASK_FLAG_NO_UI,lpVerb:windows::core::w!("open"),lpFile:PCWSTR(wide.as_ptr()),nShow:SW_SHOWNORMAL.0,..Default::default()};
    open_path_result(p,unsafe{ShellExecuteExW(&mut info)},||unsafe{
        SHOpenWithDialog(None,&OPENASINFO{pcszFile:PCWSTR(wide.as_ptr()),oaifInFlags:OAIF_EXEC,..Default::default()})
    })
}

#[cfg(windows)]
fn open_path_result(p:&std::path::Path,result:windows::core::Result<()>,choose:impl FnOnce()->windows::core::Result<()>)->Result<(),String>{
    use windows::Win32::Foundation::{ERROR_CANCELLED,ERROR_NO_ASSOCIATION};
    let result=match result{
        Err(error) if error.code()==windows::core::HRESULT::from_win32(ERROR_NO_ASSOCIATION.0)&&p.is_file()=>choose(),
        other=>other,
    };
    match result{
        Err(error) if error.code()==windows::core::HRESULT::from_win32(ERROR_CANCELLED.0)=>Ok(()),
        other=>other.map_err(|_|"无法打开，请检查文件位置和默认应用".into()),
    }
}

#[cfg(target_os = "macos")]
fn open_path(p: &std::path::Path)->Result<(),String> {daozai::native_mac::open_path(p)}

#[cfg(not(any(windows, target_os = "macos")))]
fn open_path(_p: &std::path::Path)->Result<(),String> {Ok(())}

#[cfg(all(test,windows))]
mod open_path_tests {
    use super::*;
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED,ERROR_CANCELLED,ERROR_FILE_NOT_FOUND,ERROR_NO_ASSOCIATION};
    fn error(code:windows::Win32::Foundation::WIN32_ERROR)->windows::core::Error{windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code.0))}

    #[test]
    fn unassociated_files_offer_open_with_and_cancellation_is_normal(){
        let path=std::env::temp_dir().join(format!("岛仔 无关联-{}.daozai-open-test",std::process::id()));
        std::fs::write(&path,b"fixture").unwrap();
        for cancel in [false,true]{
            let mut chosen=false;
            let result=open_path_result(&path,Err(error(ERROR_NO_ASSOCIATION)),||{chosen=true;if cancel{Err(error(ERROR_CANCELLED))}else{Ok(())}});
            std::fs::remove_file(&path).unwrap();
            assert!(chosen,"文件没有默认关联时应提供系统打开方式");
            assert_eq!(result,Ok(()),"用户取消选择不应显示打开失败");
            if !cancel{std::fs::write(&path,b"fixture").unwrap();}
        }
    }

    #[test]
    fn default_apps_urls_and_other_errors_never_open_the_file_picker(){
        let file=std::env::temp_dir().join(format!("daozai-open-errors-{}",std::process::id()));
        std::fs::write(&file,b"fixture").unwrap();
        for result in [Ok(()),Err(error(ERROR_ACCESS_DENIED)),Err(error(ERROR_FILE_NOT_FOUND))]{
            let success=result.is_ok();
            let actual=open_path_result(&file,result,||panic!("已有默认程序或其他打开错误不应弹出选择器"));
            assert_eq!(actual.is_ok(),success);
        }
        assert!(open_path_result(&file,Err(error(ERROR_NO_ASSOCIATION)),||Err(error(ERROR_ACCESS_DENIED))).is_err(),"选择器失败应保留错误提示");
        std::fs::remove_file(file).unwrap();
        for (path,result,success) in [
            ("https://example.com",Ok(()),true),
            ("https://example.com",Err(error(ERROR_NO_ASSOCIATION)),false),
            ("missing.daozai-open-test",Err(error(ERROR_NO_ASSOCIATION)),false),
            ("missing.daozai-open-test",Err(error(ERROR_FILE_NOT_FOUND)),false),
            ("blocked.daozai-open-test",Err(error(ERROR_ACCESS_DENIED)),false),
        ]{
            let actual=open_path_result(std::path::Path::new(path),result,||panic!("非文件关联问题不能弹出打开方式"));
            assert_eq!(actual.is_ok(),success);
        }
    }
}

fn main() -> std::process::ExitCode {
    // 提权传感器助手：由「深度传感器」开关以 runas 拉起，只负责写 JSON，
    // 不建窗口、不碰 UI，识别到标记就直接跑循环，绝不能落到正常启动路径。
    #[cfg(windows)]
    if daozai::monitor_elevated::is_helper_invocation() {
        daozai::monitor_elevated::run_helper();
    }
    diagnostics::install();
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            diagnostics::report("岛仔启动或运行失败。", &error.to_string());
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> eframe::Result<()> {
    // 自动重启或「立即重启」拉起的新进程：先等旧进程退出，再做单实例检查。
    diagnostics::wait_for_previous_instance();
    // 单实例（与原版同名互斥体）
    #[cfg(windows)]
    if !daozai::tray::single_instance() {
        if !daozai::tray::activate_existing(std::env::args().any(|arg|arg=="--calendar")) {
            diagnostics::report("岛仔已在运行，但暂时无法打开窗口。\n请稍后重试；若仍无法打开，请在任务管理器的“详细信息”中结束 daozai.exe 后重试。", "已有实例可能正在启动或已无响应。请稍后重试；若仍无法打开，请在任务管理器的“详细信息”中结束 daozai.exe，再重新启动。");
        }
        return Ok(());
    }
    #[cfg(windows)]
    std::thread::spawn(daozai::record_install_size);
    diagnostics::startup("初始化图形窗口");
    let viewport = egui::ViewportBuilder::default()
        .with_title("岛仔").with_icon(daozai::theme::app_icon())
        .with_inner_size([app::CANVAS_W, app::WIN_H])
        .with_decorations(false)
        .with_transparent(true)
        .with_active(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_visible(false);
    let opts = eframe::NativeOptions { viewport, vsync: !cfg!(windows), ..Default::default() };
    graphics::run(opts,|opts|eframe::run_native("岛仔", opts, Box::new(|cc| Ok(Box::new(Shell::new(cc))))))
}
