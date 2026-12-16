//! 课表（NOS）的设置层：设置窗口里的「课表」页签。
//!
//! `nos.rs` 在后台拉取课表。这里配置连接和显示选项，并列出今日课程。
//! 令牌只存进系统凭据库（Windows 凭据管理器 / macOS 钥匙串）。

use eframe::egui::{self, RichText};

use crate::app::{App, Cmd};
use crate::extras::{setting_row, settings_card, settings_label};

impl App {
    pub(crate) fn nos_settings(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        let mut pending: Vec<Cmd> = Vec::new();

        // ------------------------------------------------ 连接信息
        // 地址存设置文件，令牌只进凭据管理器。输入框缓冲必须留在 App 上跨帧复用，
        // 每帧从设置/凭据管理器重建会让刚输入的字符下一帧立刻消失。
        if self.nos_url_draft.is_none() {
            self.nos_url_draft = Some(self.settings.nos_base_url.clone());
        }
        if self.nos_token_draft.is_none() {
            self.nos_token_draft = Some(crate::nos::secrets::load().unwrap_or_default());
        }
        // 「是否已保存」只查缓存，不读钥匙串：这一行每帧都会执行，
        // 直接读会在 macOS 上不停弹授权框（用户点「始终允许」也追不上）。
        let token_known = crate::nos::secrets::cached_state().unwrap_or(false);

        settings_label(ui, "连接");
        settings_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("服务器地址").size(13.0));
                ui.text_edit_singleline(self.nos_url_draft.as_mut().expect("地址草稿已初始化"));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("访问令牌").size(13.0));
                ui.text_edit_singleline(self.nos_token_draft.as_mut().expect("令牌草稿已初始化"));
                if token_known && self.nos_token_draft.as_deref().is_some_and(|value| value.is_empty()) {
                    ui.label(RichText::new("已保存（输入新值可替换）").size(11.5).color(egui::Color32::from_gray(150)));
                }
            });
            ui.add_space(4.0);
            ui.small("令牌由服务端环境变量 NOS_API_TOKEN 提供；服务器未配置时接口一律拒绝访问。");
            // macOS 不能写 cfg 到语句上：这里按运行平台选文案，编译期仍是一个分支。
            ui.small(if cfg!(target_os = "macos") {
                "令牌只存进 macOS 钥匙串，不写入配置文件；首次读取时系统会弹出钥匙串授权，请点「允许」。"
            } else {
                "令牌只存进 Windows 凭据管理器，不写入配置文件。"
            });
            ui.small("地址填到站点根即可，例如 http://192.168.1.10:8000 。");
        });

        // 操作按钮：保存并测试 / 立即刷新 / 忘记令牌。
        // 按钮读的是同一份草稿，避免「输入框显示 A、实际保存 B」。
        let url = self.nos_url_draft.clone().unwrap_or_default();
        let token = self.nos_token_draft.clone().unwrap_or_default();
        settings_card(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("保存令牌").clicked() {
                    let value = token.trim().to_string();
                    if value.is_empty() {
                        self.say("请先填写服务器的访问令牌");
                    } else {
                        match crate::nos::secrets::save(&value) {
                            Ok(()) => {
                                self.nos_token_draft = Some(value);
                                self.say(if cfg!(target_os = "macos") { "访问令牌已保存到 macOS 钥匙串" } else { "访问令牌已保存到 Windows 凭据管理器" });
                            }
                            Err(error)=>self.say(format!("保存令牌失败：{error}")),
                        }
                    }
                }
                if ui.button("保存并测试连接").clicked() {
                    let token = token.trim().to_string();
                    let url = url.trim().to_string();
                    self.nos_url_draft = Some(url.clone());
                    self.nos_token_draft = Some(token.clone());
                    if !token.is_empty() {
                        let _ = crate::nos::secrets::save(&token);
                    }
                    self.settings.nos_base_url = url.clone();
                    self.settings.nos_enabled = true;
                    self.settings.save();
                    pending.push(Cmd::NosTest(url, token));
                    pending.push(Cmd::NosReconfigure);
                }
            });
            ui.horizontal(|ui| {
                if ui.button("立即刷新").clicked() {
                    pending.push(Cmd::NosRefresh);
                }
                if ui.button("忘记令牌").clicked() {
                    crate::nos::secrets::delete();
                    self.nos_token_draft = Some(String::new());
                }
            });
            ui.add_space(3.0);
            if let Some(error) = self.nos_error.clone() {
                ui.label(RichText::new(format!("连接失败：{error}")).size(11.5).color(egui::Color32::from_rgb(230,120,110)));
            } else if let Some(agenda) = self.nos_agenda.as_ref() {
                let courses = agenda.events.iter().filter(|e| e.is_course()).count();
                let semester = if self.nos_semester.is_empty() {
                    "未设置学期".to_string()
                } else {
                    self.nos_semester.clone()
                };
                ui.label(RichText::new(format!(
                    "已连接 · {semester} · 本次共 {courses} 节课"
                )).size(11.5));
            } else {
                ui.small("保存后会在后台自动同步，每 5 分钟刷新一次。");
            }
        });

        settings_label(ui, "显示");
        settings_card(ui, |ui| {
            setting_row(ui, "启用课表", "从「不止课表」读取课表并并入日程页", &mut self.settings.nos_enabled);
            ui.separator();
            setting_row(ui, "常驻栏显示下一节课", "收起时显示下一节课的开始时刻与课名；课间改显示还剩几分钟", &mut self.settings.show_course);
            ui.add_space(3.0);
            ui.small("常驻栏平时显示「下一节课」，课间显示「课间 8′」；完整课表在日程页里与其它日历一起显示。");
        });

        // 今日课程一览：让用户在设置里就能确认拉到的数据对不对。
        if let Some(agenda) = self.nos_agenda.as_ref() {
            let today = chrono::Local::now().date_naive();
            let key = today.format("%Y-%m-%d").to_string();
            let courses = agenda.today_courses(&key);
            settings_label(ui, "今日课程");
            settings_card(ui, |ui| {
                if courses.is_empty() {
                    ui.small("今天没有课。");
                } else {
                    for event in courses {
                        let clock = crate::nos::clock_label(&event.start_time);
                        let place = event.place();
                        let text = if place.is_empty() {
                            format!("{clock} {}", event.title)
                        } else {
                            format!("{clock} {} · {place}", event.title)
                        };
                        ui.label(RichText::new(text).size(12.5));
                    }
                }
            });
        }

        self.pending.extend(pending);
    }
}
