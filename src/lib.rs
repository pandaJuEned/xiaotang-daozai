//! 岛仔：Windows 顶部「灵动岛」。
//!
//! - `app` / `pages`：与平台无关的界面与动效（外壳与录制器共用）
//! - `anim` / `paint` / `shape` / `theme`：弹簧、矢量绘制、面板轮廓、配色字体
//! - `model` / `lyrics` / `smtc` / `icons`：数据、歌词、系统媒体、文件图标
//! - `monitor`：系统监控纯逻辑（速率、单位、流量、阈值），平台无关
//! - `native` / `tray`：仅 Windows 的窗口区域、命中穿透与托盘

pub mod display_layout;
mod mail_privacy;
pub mod poll_clock;
pub mod secret_cache;
pub mod remote_pages;
pub mod resources;
pub mod anim;
pub mod app;
pub mod messenger;
pub mod child_process;
mod settings_window;
pub mod bt;
mod bluetooth_ui;
pub mod calendar;
mod calendar_ui;
mod local_calendar;
mod lunar_calendar;
mod calendar_editor;
pub mod glass;
pub mod skin_paint;
pub mod icons;
pub mod input;
pub mod lyrics;
pub mod mail;
pub mod mail_format;
mod mail_reader;
pub mod mail_manage;
mod mail_manage_ui;
pub mod clipboard;
pub mod side_dock;
mod task_picker;
pub mod model;
pub mod monitor;
pub mod webdav;
pub mod webdav_nos;
#[cfg(any(windows, target_os = "macos"))]
pub mod webdav_player;
pub mod webdav_ui;
pub mod renderer;
pub mod otp;
pub mod quota;
pub mod quota_history;
mod quota_limit;
mod quota_ui;
pub mod weather;
mod weather_ui;
mod time_island;
mod weather_source_ui;
mod qweather;
pub mod nos;
pub mod nos_life;
mod nos_ui;
pub mod sync;
pub mod sync_calendar;
pub mod sync_focus;
pub mod sync_map;
pub mod sync_settings;
pub mod sync_water;
mod sync_ui;
mod pages;
mod extras;
mod monitor_page;
mod monitor_ui;
mod monitor_widget;
#[cfg(windows)]
mod performance;
#[cfg(windows)]
mod monitor_gpu;
#[cfg(windows)]
mod monitor_wmi;
#[cfg(windows)]
pub mod monitor_elevated;
mod pet;
mod pet_expressions;
mod bar_layout;
mod resident_settings;
mod resident_date;
mod todo_settings;
mod life_settings;
mod avoidance;
mod focus_bar;
#[cfg(windows)]
pub mod backdrop;
#[cfg(windows)]
pub mod composition;
#[cfg(windows)]
pub mod system;
#[cfg(windows)]
pub mod monitor_win;
#[cfg(target_os = "macos")]
pub mod monitor_mac;
pub mod paint;
pub mod shape;
mod fluid;
pub mod smtc;
pub mod music_volume;
pub mod theme;
pub mod settings_theme;
mod updates;
#[cfg(windows)]
pub use updates::record_install_size;

#[cfg(windows)]
pub mod native;
#[cfg(target_os = "macos")]
pub mod native_mac;
#[cfg(windows)]
pub mod wechat;
#[cfg(windows)]
pub mod tray;

#[cfg(test)]
mod ui_tests;
#[cfg(test)]
#[path = "bin/daozai-record/raster.rs"]
mod preview_raster;
