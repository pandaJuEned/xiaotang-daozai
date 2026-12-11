//! macOS 原生窗口适配：置顶层级、点击穿透与屏幕工作区。
//!
//! eframe/winit 的默认 `always_on_top` 在 macOS 上只到浮动层级，普通应用窗口获得焦点后仍可能盖住小岛；
//! 这里直接把 NSWindow 提到状态栏层级，并让透明画布在鼠标不在岛体上时忽略所有事件。

use eframe::egui::Pos2;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSStatusWindowLevel, NSView, NSWindow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// 主窗口的原生句柄封装。持有 NSWindow，生命周期与 eframe 窗口一致。
pub struct Window {
    ns_window: Retained<NSWindow>,
    passthrough: bool,
}

// 原生窗口只在 UI 线程访问。
unsafe impl Send for Window {}

/// 切换窗口坐标基准：左下原点 → 左上原点。
///
/// AppKit 的全局坐标以「主屏左下角」为原点，而 winit 的 `set_outer_position`
/// 按 `CGDisplay::main()` 的高度翻转。两处必须用同一基准，否则主屏不是坐标
/// 最高那块屏时，岛体会被整体下移，表现为「跑到屏幕最下面」。
pub fn flip_basis() -> Option<f64> {
    flip_basis_for(MainThreadMarker::new()?)
}

fn flip_basis_for(mtm: MainThreadMarker) -> Option<f64> {
    // 全局坐标原点就是原点那块屏的左下角（frame.origin == (0,0)），与 winit 的判定一致。
    let screens = objc2_app_kit::NSScreen::screens(mtm);
    let mut basis = None;
    for screen in screens.iter() {
        let frame = screen.frame();
        if frame.origin.x == 0.0 && frame.origin.y == 0.0 {
            basis = Some(frame.size.height);
        }
    }
    basis.or_else(|| objc2_app_kit::NSScreen::mainScreen(mtm).map(|screen| screen.frame().size.height))
}

impl Window {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let handle = cc.window_handle().ok()?;
        let raw = handle.as_raw();
        let RawWindowHandle::AppKit(appkit) = raw else {
            return None;
        };
        let view = unsafe { &*(appkit.ns_view.as_ptr() as *const NSView) };
        let ns_window = view.window()?;
        unsafe {
            // 状态栏层级：即使其它应用在前台，小岛也始终可见。
            ns_window.setLevel(NSStatusWindowLevel);
            ns_window.setIgnoresMouseEvents(true);
        }
        Some(Self { ns_window, passthrough: true })
    }

    /// 点击岛体时把应用和窗口显式提到前台，并让窗口成为键盘窗口。
    ///
    /// LSUIElement（菜单栏应用）在部分场景下不会因为一次点击自动取得键盘焦点，
    /// 表现为按钮能点、输入框却打不了字；这里补一次显式激活。
    pub fn activate(&mut self) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        if app.isActive() && self.ns_window.isKeyWindow() {
            return;
        }
        #[allow(deprecated)]
        unsafe {
            app.activateIgnoringOtherApps(true);
            self.ns_window.makeKeyAndOrderFront(None);
        }
    }

    /// 鼠标不在岛体命中区时让整块透明画布穿透；光标进入命中区后恢复接收点击。
    /// 使用全局光标坐标判断，窗口忽略事件期间也能感知到光标进入。
    pub fn set_passthrough(&mut self, ignore: bool) {
        if self.passthrough == ignore {
            return;
        }
        self.passthrough = ignore;
        unsafe {
            self.ns_window.setIgnoresMouseEvents(ignore);
        }
    }

    /// 窗口左上角在屏幕上的逻辑点坐标（左上原点），与 `backdrop_points` 同一坐标系。
    ///
    /// AppKit 的窗口 frame 是左下原点，直接拿来用会让取样点上下颠倒；
    /// 这里按坐标原点那块屏的高度换算成左上原点，再做一次屏幕截取。
    pub fn logical_origin(&self) -> Option<Pos2> {
        let frame = unsafe { self.ns_window.frame() };
        let height = flip_basis()?;
        Some(Pos2::new(frame.origin.x as f32, (height - frame.origin.y - frame.size.height) as f32))
    }

    /// 直接摆放主窗口：左上角落在 `origin`（左上原点逻辑点），内容区为 `size` 逻辑点。
    ///
    /// eframe 的 `InnerSize` + `OuterPosition` 是两条独立命令，且都会先经过 winit 的
    /// 「主屏高度」翻转换算；一旦主屏不是坐标最高的一块屏，换算基准就和
    /// `display_layout` 的全局顶边不同，岛体被整体推到屏幕底部。
    /// 这里改由 AppKit 按左上原点一次算好左下原点的 frame，并返回实际生效的几何，
    /// 让调用方用真实值校准，而不是相信「下发过就等于到位」。
    pub fn place(&self, origin: Pos2, size: (f32, f32)) -> Option<(f32, f32, f32, f32)> {
        let mtm = MainThreadMarker::new()?;
        let height = flip_basis_for(mtm)?;
        let frame = objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::new(origin.x as f64, height - origin.y as f64 - size.1 as f64),
            objc2_foundation::NSSize::new(size.0 as f64, size.1 as f64),
        );
        unsafe { self.ns_window.setFrame_display(frame, false) };
        self.frame()
    }

    /// 窗口当前的左上原点（左上原点逻辑点）与内容区尺寸。用于核对是否真的落在目标位置。
    pub fn frame(&self) -> Option<(f32, f32, f32, f32)> {
        let mtm = MainThreadMarker::new()?;
        let height = flip_basis_for(mtm)?;
        let frame = unsafe { self.ns_window.contentRectForFrameRect(self.ns_window.frame()) };
        Some((
            frame.origin.x as f32,
            (height - frame.origin.y - frame.size.height) as f32,
            frame.size.width as f32,
            frame.size.height as f32,
        ))
    }
}

/// 把指定标题的窗口提到前台并设为键盘窗口。
///
/// 设置窗口是多视口，首次显示时可能在窗口尚未可见时就发出 `Focus`，导致命令被忽略；
/// 设置窗口创建后调用这里补一次激活，输入框才能立即接收键盘。
pub fn activate_window_titled(title: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    unsafe {
        app.activateIgnoringOtherApps(true);
    }
    for window in app.windows().iter() {
        if window.title().to_string() == title {
            unsafe { window.makeKeyAndOrderFront(None) };
        }
    }
}

/// 列出所有显示器，坐标统一为「左上原点、逻辑点」，与 `display_layout` 的 Windows 口径一致。
pub fn connected() -> Vec<crate::display_layout::Display> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let screens = objc2_app_kit::NSScreen::screens(mtm);
    // AppKit 的 y 轴从左下起算，原点在主屏左下角；换算成左上原点必须用**同一个基准**，
    // 也就是原点那块屏的高度。这里曾经取所有屏幕的最大顶边，主屏不是最上面那块时
    // 整个坐标系会整体下移，岛体被摆到屏幕下方（表现为「突然跑到最下面」）。
    let Some(basis) = flip_basis_for(mtm) else {
        return Vec::new();
    };
    let primary = objc2_app_kit::NSScreen::mainScreen(mtm);
    let mut out = Vec::new();
    for (index, screen) in screens.iter().enumerate() {
        let frame = screen.frame();
        let visible = screen.visibleFrame();
        let left = frame.origin.x.round() as i32;
        let top = (basis - frame.origin.y - frame.size.height).round() as i32;
        let right = (frame.origin.x + frame.size.width).round() as i32;
        let bottom = (basis - frame.origin.y).round() as i32;
        let work_top = (basis - visible.origin.y - visible.size.height).round() as i32;
        let is_primary = primary.as_ref().is_some_and(|p| Retained::as_ptr(p) == Retained::as_ptr(&screen));
        let label = format!(
            "显示器 {}{} · {} × {}",
            index + 1,
            if is_primary { " · 主屏" } else { "" },
            frame.size.width.round() as i32,
            frame.size.height.round() as i32,
        );
        out.push(crate::display_layout::Display {
            id: format!("mac-screen-{index}"),
            label,
            bounds: crate::display_layout::Bounds { left, top, right, bottom },
            work_top,
            primary: is_primary,
        });
    }
    out
}

/// 毛玻璃皮肤的背景亮度采样（macOS）。
///
/// 与 Windows 的 `backdrop` 同一职责：在岛体四周取少量屏幕像素估计身后明暗，
/// 让玻璃着色刚好保证白字可读。截屏取点较重，放在后台线程里每 1.5 秒采一次。
pub struct Backdrop {
    shared: std::sync::Arc<std::sync::Mutex<BackdropShared>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
struct BackdropShared {
    points: Vec<(f64, f64)>,
    color: Option<[f32; 3]>,
}

impl Backdrop {
    pub fn start() -> Self {
        let shared = std::sync::Arc::new(std::sync::Mutex::new(BackdropShared::default()));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (state, flag) = (shared.clone(), stop.clone());
        let _ = std::thread::Builder::new().name("daozai-backdrop".into()).spawn(move || {
            while !flag.load(std::sync::atomic::Ordering::Relaxed) {
                let points = state.lock().map(|s| s.points.clone()).unwrap_or_default();
                if !points.is_empty() {
                    if let Some(color) = crate::glass::backdrop_estimate(&sample(&points)) {
                        if let Ok(mut s) = state.lock() {
                            s.color = Some(color);
                        }
                    }
                }
                for _ in 0..15 {
                    if flag.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        });
        Self { shared, stop }
    }

    /// 采样点（屏幕逻辑点，左上原点）。
    pub fn set_points(&self, points: Vec<(f64, f64)>) {
        if let Ok(mut s) = self.shared.lock() {
            if s.points != points {
                s.points = points;
            }
        }
    }

    pub fn color(&self) -> Option<[f32; 3]> {
        self.shared.lock().ok().and_then(|s| s.color)
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// 取一小块屏幕区域的均色。
///
/// 每个点都要跟窗口服务器要一张小图，几十个点就是几十次往返；因此沿用 Windows 的
/// 1.5 秒采样节奏，并把结果缓存起来，只在光标/布局变化时才重算。
fn sample(points: &[(f64, f64)]) -> Vec<[f32; 3]> {
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    use core_graphics::window::{
        kCGWindowImageBoundsIgnoreFraming, kCGWindowImageShouldBeOpaque, CGWindowListCreateImage,
    };
    const ON_SCREEN_ONLY: u32 = 1;
    const NULL_WINDOW: u32 = 0;
    let mut out = Vec::new();
    for &(x, y) in points {
        let rect = CGRect::new(&CGPoint::new(x - 2.0, y - 2.0), &CGSize::new(5.0, 5.0));
        let image = unsafe {
            CGWindowListCreateImage(
                rect,
                ON_SCREEN_ONLY,
                NULL_WINDOW,
                kCGWindowImageBoundsIgnoreFraming | kCGWindowImageShouldBeOpaque,
            )
        };
        if image.is_null() {
            continue;
        }
        // CGWindowListCreateImage 返回的是 +1 引用，交给 foreign-types 管理释放。
        let image = unsafe { <core_graphics::image::CGImage as foreign_types::ForeignType>::from_ptr(image) };
        let (width, height, bpr) = (image.width(), image.height(), image.bytes_per_row());
        if width == 0 || height == 0 || bpr < width * 4 {
            continue;
        }
        let data = image.data();
        let bytes = data.bytes();
        let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
        for row in 0..height {
            for col in 0..width {
                let at = row * bpr + col * 4;
                let Some(px) = bytes.get(at..at + 4) else { continue };
                // 屏幕截图是 BGRA（预乘）。
                if px[3] < 8 {
                    continue;
                }
                r += px[2] as u64;
                g += px[1] as u64;
                b += px[0] as u64;
                n += 1;
            }
        }
        if n == 0 {
            continue;
        }
        out.push([(r / n) as f32 / 255.0, (g / n) as f32 / 255.0, (b / n) as f32 / 255.0]);
    }
    out
}

// ---------------------------------------------------------------------------
// 系统集成：与 Windows 的 `daozai::system` / `daozai::tray` 一一对应。
//
// macOS 上没有等价的 Win32 接口，全部改走系统自带的命令行工具与 AppleScript：
// `open` 用默认程序打开文件或网址，`osascript` 负责文件选择、Finder 定位、
// 开机项、系统音量与通知中心。都放在独立进程里跑，不阻塞界面线程。
// ---------------------------------------------------------------------------

/// 用默认程序打开文件或网址（等价 `ShellExecute`）。
pub fn open_path(path: &std::path::Path) -> Result<(), String> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(path)
        .status()
        .map_err(|error| format!("无法调用 open：{error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("无法打开，请检查文件位置和默认应用".into())
    }
}

/// 在访达中显示并选中文件（等价 `explorer /select,`）。
pub fn reveal(path: &std::path::Path) -> Result<(), String> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .status()
        .map_err(|error| format!("无法调用 open：{error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("无法在访达中显示".into())
    }
}

fn osascript(script: &str) -> Result<String, String> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|error| format!("无法调用 osascript：{error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// 选择文件（等价 `IFileOpenDialog`）。`multiple` 时用换行分隔的 POSIX 路径返回。
pub fn pick_files(multiple: bool) -> Result<Vec<std::path::PathBuf>, String> {
    pick_files_for("选择文件", multiple)
}

pub fn pick_files_for(_title: &str, multiple: bool) -> Result<Vec<std::path::PathBuf>, String> {
    let script = if multiple {
        "set out to \"\"
repeat
    set f to choose file with prompt \"选择文件\" with multiple selections allowed
    repeat with one in f
        set out to out & POSIX path of one & \"\n\"
    end repeat
    exit repeat
end repeat
return out"
    } else {
        "set f to choose file with prompt \"选择文件\"
return POSIX path of f"
    };
    // 用户点「取消」时 osascript 以 -128 退出，按「没有选择」处理。
    match osascript(script) {
        Ok(text) => Ok(text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(std::path::PathBuf::from)
            .collect()),
        Err(error) if error.contains("-128") => Ok(Vec::new()),
        Err(error) => Err(format!("无法选择文件：{error}")),
    }
}

/// 选择文件夹。
pub fn pick_folder(prompt: &str) -> Result<Option<std::path::PathBuf>, String> {
    let script = format!(
        "set f to choose folder with prompt \"{prompt}\"\nreturn POSIX path of f"
    );
    match osascript(&script) {
        Ok(text) if !text.is_empty() => Ok(Some(std::path::PathBuf::from(text))),
        Ok(_) => Ok(None),
        Err(error) if error.contains("-128") => Ok(None),
        Err(error) => Err(format!("无法选择文件夹：{error}")),
    }
}

/// 把文件拖出到其它应用：macOS 上先揭示到访达，用户自行拖走。
pub fn drag_file(path: &std::path::Path) -> Result<(), String> {
    reveal(path)
}

/// 登录时启动（等价 HKCU\\Run）：写用户的 LaunchAgents。
pub fn set_autostart(on: bool) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|_| "读不到 HOME 目录".to_string())?;
    let dir = std::path::PathBuf::from(&home).join("Library/LaunchAgents");
    let plist = dir.join("asia.redbrick.daozai.plist");
    if !on {
        if plist.exists() {
            std::fs::remove_file(&plist).map_err(|error| format!("无法移除开机启动项：{error}"))?;
        }
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let body = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>asia.redbrick.daozai</string>
    <key>ProgramArguments</key>
    <array><string>{}</string></array>
    <key>RunAtLoad</key><true/>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#,
        exe.display()
    );
    std::fs::create_dir_all(&dir).map_err(|error| format!("无法创建 LaunchAgents 目录：{error}"))?;
    std::fs::write(&plist, body).map_err(|error| format!("无法写入开机启动项：{error}"))?;
    Ok(())
}

pub fn autostart_enabled() -> bool {
    std::env::var("HOME")
        .map(|home| std::path::PathBuf::from(home).join("Library/LaunchAgents/asia.redbrick.daozai.plist").exists())
        .unwrap_or(false)
}

/// 设置系统主音量（0..100）。等价 `ISimpleAudioVolume` / `IAudioEndpointVolume`。
pub fn set_volume(percent: u32) {
    let value = percent.min(100);
    let _ = osascript(&format!("set volume output volume {value}"));
}

pub fn toggle_mute() -> Option<bool> {
    let muted = osascript("output muted of (get volume settings)").ok()?.eq_ignore_ascii_case("true");
    let _ = osascript(&format!("set volume output muted {}", if muted { "false" } else { "true" }));
    Some(!muted)
}

/// 系统通知（等价托盘气泡）。没有应用包标识时用 `osascript` 的 display notification，
/// 常驻进程可能会因为没有 Bundle ID 而不能注册 UNUserNotificationCenter，因此走脚本更可靠。
pub fn notify(title: &str, body: &str, sound: bool) -> Result<(), String> {
    // 转义成 AppleScript 字符串字面量。
    let escape = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
    let with_sound = if sound { " with sound name \"Ping\"" } else { "" };
    osascript(&format!(
        "display notification \"{}\" with title \"{}\"{}",
        escape(body),
        escape(title),
        with_sound
    ))
    .map(|_| ())
}

// ---------------------------------------------------------------------------
// 菜单栏状态项：Windows 的托盘在 macOS 上对应 NSStatusItem。
//
// 目的与 Windows 托盘一致：不打开岛体也能找到入口，并且能真正退出程序
// （macOS 上 Dock 图标是可选的，没有状态项就只能强制结束进程）。
// 菜单动作只把事件推进队列，由界面线程每帧取走，避免在 Objective-C 回调里改应用状态。
// ---------------------------------------------------------------------------

use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSString, NSObjectProtocol};

/// 菜单项的点击结果，界面线程每帧取走。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    Settings,
    ToggleAutostart,
    Quit,
}

#[derive(Default)]
struct MenuQueue {
    events: std::sync::Mutex<Vec<MenuEvent>>,
}

static MENU: std::sync::OnceLock<MenuQueue> = std::sync::OnceLock::new();

fn queue() -> &'static MenuQueue {
    MENU.get_or_init(MenuQueue::default)
}

/// 取走待处理的菜单动作。
pub fn take_events() -> Vec<MenuEvent> {
    queue().events.lock().map(|mut events| std::mem::take(&mut *events)).unwrap_or_default()
}

fn push(event: MenuEvent) {
    if let Ok(mut events) = queue().events.lock() {
        events.push(event);
    }
}

/// 菜单动作的目标对象。持有状态项，随进程存活。
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DaozaiMenuTarget"]
    #[derive(Debug)]
    pub struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    /// 菜单每次展开前重新读取开机启动项，勾选态始终与磁盘一致。
    unsafe impl NSMenuDelegate for MenuTarget {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            let enabled = autostart_enabled();
            if let Some(item) = menu.itemAtIndex(1) {
                item.setState(if enabled { NSControlStateValueOn } else { NSControlStateValueOff });
            }
        }
    }

    impl MenuTarget {
        #[unsafe(method(daozaiSettings:))]
        fn settings(&self, _sender: &NSMenuItem) {
            push(MenuEvent::Settings);
        }

        #[unsafe(method(daozaiAutostart:))]
        fn autostart(&self, _sender: &NSMenuItem) {
            push(MenuEvent::ToggleAutostart);
        }

        #[unsafe(method(daozaiQuit:))]
        fn quit(&self, _sender: &NSMenuItem) {
            push(MenuEvent::Quit);
        }
    }
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker, autostart: bool) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let item = create_item(mtm);
        let menu = unsafe { NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str("岛仔")) };
        let add = |title: &str, action: objc2::runtime::Sel, key: &str| {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc(),
                    &NSString::from_str(title),
                    Some(action),
                    &NSString::from_str(key),
                )
            };
            unsafe {
                item.setTarget(Some(&this));
                menu.addItem(&item);
            }
        };
        add("设置…", sel!(daozaiSettings:), ",");
        // 「登录时启动」的勾选态每次打开菜单时由 `menuNeedsUpdate` 刷新，避免菜单建好后与磁盘不一致。
        let start = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                &NSString::from_str("登录时启动"),
                Some(sel!(daozaiAutostart:)),
                &NSString::from_str(""),
            )
        };
        unsafe {
            start.setState(if autostart { NSControlStateValueOn } else { NSControlStateValueOff });
            start.setTarget(Some(&this));
            menu.addItem(&start);
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        add("退出岛仔", sel!(daozaiQuit:), "q");
        unsafe {
            menu.setDelegate(Some(ProtocolObject::from_ref(&*this)));
            item.setMenu(Some(&menu));
        };
        // 状态项必须与进程同寿命，否则菜单栏图标会在函数返回后消失。
        unsafe { *STATUS_ITEM.0.get() = Some(item) };
        this
    }
}

// 菜单栏图标必须与进程同寿命；只在主线程访问，因此用裸指针包一层。
struct StatusItemSlot(std::cell::UnsafeCell<Option<Retained<NSStatusItem>>>);
unsafe impl Sync for StatusItemSlot {}
static STATUS_ITEM: StatusItemSlot = StatusItemSlot(std::cell::UnsafeCell::new(None));

fn create_item(mtm: MainThreadMarker) -> Retained<NSStatusItem> {
    let bar = unsafe { NSStatusBar::systemStatusBar() };
    let item = unsafe { bar.statusItemWithLength(NSVariableStatusItemLength) };
    if let Some(button) = item.button(mtm) {
        button.setTitle(&NSString::from_str("岛"));
    }
    item
}

/// 菜单栏状态项是否存在（macOS 上「托盘」始终可用）。
pub fn available() -> bool {
    MainThreadMarker::new().is_some()
}

/// 安装菜单栏图标。持有返回的对象直到进程退出。
pub fn install_menubar(autostart: bool) -> Option<Retained<MenuTarget>> {
    let mtm = MainThreadMarker::new()?;
    Some(MenuTarget::new(mtm, autostart))
}

// ---------------------------------------------------------------------------
// macOS 的「正在播放」：对应 Windows 的 SMTC。
//
// macOS 没有公开的媒体会话 API，系统自身走的是私有框架 MediaRemote：
// 控制中心、键盘媒体键与岛仔读的是同一份 now-playing 信息。私有符号在系统更新中
// 可能变化，所以全部按需动态加载——取不到就当没有音乐，不影响其它功能。
// 回调都投递到主队列执行，采样结果写进共享状态，界面线程只读。
// ---------------------------------------------------------------------------

pub mod media_remote {
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex, OnceLock};

    /// 一次采样得到的播放信息。
    #[derive(Clone, Debug, Default)]
    pub struct Snapshot {
        pub title: String,
        pub artist: String,
        pub album: String,
        pub playing: bool,
        pub position: f64,
        pub duration: f64,
        pub sampled_at: Option<std::time::Instant>,
    }

    type Dict = *mut c_void;

    struct Api {
        get_now_playing_info: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void),
        get_is_playing: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void),
        send_command: unsafe extern "C" fn(u32, *mut c_void) -> bool,
        cfstring_get_cstring: unsafe extern "C" fn(*const c_void, *mut u8, isize, u32) -> bool,
        cfdictionary_get_value: unsafe extern "C" fn(Dict, *const c_void) -> *const c_void,
        cfnumber_get_double: unsafe extern "C" fn(*const c_void, *mut f64, u32) -> bool,
    }

    unsafe impl Send for Api {}
    unsafe impl Sync for Api {}

    const RTLD_LAZY: i32 = 0x1;
    const FRAMEWORK: &[u8] = b"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote\0";

    #[link(name = "System")]
    extern "C" {
        fn dlopen(path: *const u8, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const u8) -> *mut c_void;
    }

    fn handle() -> *mut c_void {
        static HANDLE: OnceLock<usize> = OnceLock::new();
        let value = *HANDLE.get_or_init(|| unsafe { dlopen(FRAMEWORK.as_ptr(), RTLD_LAZY) as usize });
        value as *mut c_void
    }

    fn symbol(name: &str) -> *mut c_void {
        let mut bytes = name.as_bytes().to_vec();
        bytes.push(0);
        unsafe { dlsym(handle(), bytes.as_ptr()) }
    }

    fn api() -> Option<&'static Api> {
        static API: OnceLock<Option<Api>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            if handle().is_null() {
                return None;
            }
            let info = symbol("MRMediaRemoteGetNowPlayingInfo");
            let playing = symbol("MRMediaRemoteGetNowPlayingApplicationIsPlaying");
            let command = symbol("MRMediaRemoteSendCommand");
            let cstr = symbol("CFStringGetCString");
            let dict_get = symbol("CFDictionaryGetValue");
            let num_get = symbol("CFNumberGetValue");
            if [info, playing, command, cstr, dict_get, num_get].iter().any(|p| p.is_null()) {
                return None;
            }
            Some(Api {
                get_now_playing_info: std::mem::transmute(info),
                get_is_playing: std::mem::transmute(playing),
                send_command: std::mem::transmute(command),
                cfstring_get_cstring: std::mem::transmute(cstr),
                cfdictionary_get_value: std::mem::transmute(dict_get),
                cfnumber_get_double: std::mem::transmute(num_get),
            })
        })
        .as_ref()
    }

    /// 现在是否接得上系统媒体会话。
    pub fn available() -> bool {
        api().is_some()
    }

    static CURRENT: Mutex<Option<Snapshot>> = Mutex::new(None);

    pub fn current() -> Option<Snapshot> {
        CURRENT.lock().ok().and_then(|s| s.clone())
    }

    fn store(snapshot: Snapshot) {
        if let Ok(mut slot) = CURRENT.lock() {
            *slot = Some(snapshot);
        }
    }

    /// 取 MediaRemote 暴露的 CFString 常量值（符号本身是指向 CFStringRef 的变量）。
    unsafe fn constant(name: &str) -> *const c_void {
        let sym = symbol(name);
        if sym.is_null() {
            return std::ptr::null();
        }
        *(sym as *const *const c_void)
    }

    unsafe fn string_field(api: &Api, dict: Dict, key: &str) -> String {
        let k = constant(key);
        if k.is_null() || dict.is_null() {
            return String::new();
        }
        let value = (api.cfdictionary_get_value)(dict, k);
        if value.is_null() {
            return String::new();
        }
        // kCFStringEncodingUTF8 = 0x08000100
        let mut buffer = vec![0u8; 1024];
        if (api.cfstring_get_cstring)(value, buffer.as_mut_ptr(), buffer.len() as isize, 0x0800_0100) {
            let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
            return String::from_utf8_lossy(&buffer[..end]).into_owned();
        }
        String::new()
    }

    unsafe fn number_field(api: &Api, dict: Dict, key: &str) -> f64 {
        let k = constant(key);
        if k.is_null() || dict.is_null() {
            return 0.0;
        }
        let value = (api.cfdictionary_get_value)(dict, k);
        if value.is_null() {
            return 0.0;
        }
        // kCFNumberFloat64Type = 6
        let mut out = 0.0f64;
        if (api.cfnumber_get_double)(value, &mut out, 6) {
            out
        } else {
            0.0
        }
    }

    /// 已播放秒数与总时长。
    pub fn progress() -> Option<(f64, f64)> {
        let snapshot = current()?;
        let mut position = snapshot.position;
        if snapshot.playing {
            if let Some(at) = snapshot.sampled_at {
                position += at.elapsed().as_secs_f64();
            }
        }
        Some((position, snapshot.duration))
    }

    /// 发一条采样请求。
    pub fn poll() {
        let Some(remote) = api() else { return };
        // 回调必须排在主队列上；dispatch2 已经链接了 libSystem 的该符号。
        let queue = dispatch2::DispatchQueue::main() as *const _ as *mut c_void;
        let playing = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&playing);
        // 回调签名是 (CFTypeRef, CFErrorRef)，块必须按同样的两个参数声明。
        let bool_block = block2::RcBlock::new(move |value: *mut c_void, _error: *mut c_void| {
            // MediaRemote 把布尔结果包在一个 CFBoolean 里；非空即视为在播放。
            flag.store(!value.is_null(), std::sync::atomic::Ordering::Relaxed);
        });
        unsafe {
            (remote.get_is_playing)(queue, &*bool_block as *const _ as *mut c_void, std::ptr::null_mut());
        }
        let info_block = block2::RcBlock::new(move |dict: *mut c_void, _error: *mut c_void| {
            let Some(remote) = api() else { return };
            if dict.is_null() {
                store(Snapshot::default());
                return;
            }
            unsafe {
                store(Snapshot {
                    title: string_field(remote, dict, "kMRMediaRemoteNowPlayingInfoTitle"),
                    artist: string_field(remote, dict, "kMRMediaRemoteNowPlayingInfoArtist"),
                    album: string_field(remote, dict, "kMRMediaRemoteNowPlayingInfoAlbum"),
                    playing: playing.load(std::sync::atomic::Ordering::Relaxed),
                    position: number_field(remote, dict, "kMRMediaRemoteNowPlayingInfoElapsedTime"),
                    duration: number_field(remote, dict, "kMRMediaRemoteNowPlayingInfoDuration"),
                    sampled_at: Some(std::time::Instant::now()),
                });
            }
        });
        unsafe {
            (remote.get_now_playing_info)(queue, &*info_block as *const _ as *mut c_void, std::ptr::null_mut());
        }
    }

    /// 播放控制命令（取值对齐 MediaRemote 的 `MRMediaRemoteCommand`）。
    pub fn send(command: MediaCommand) -> bool {
        let Some(remote) = api() else { return false };
        let code = match command {
            MediaCommand::Toggle => 2,
            MediaCommand::Pause => 1,
            MediaCommand::Next => 4,
            MediaCommand::Prev => 5,
        };
        unsafe { (remote.send_command)(code, std::ptr::null_mut()) }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum MediaCommand {
        Toggle,
        Pause,
        Next,
        Prev,
    }

}

