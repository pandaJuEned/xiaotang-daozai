//! 设置 → 生活编辑：直接写回 NOS 的事项 / 宠物 / 资产。
//!
//! 岛内待办页只看不写；真正的编辑放在设置窗口里，空间足够放表单。
//! 所有写操作都走 `Cmd::NosLifeWrite`，由外壳在后台线程调用 NOS 的
//! `/api/daozai/*` PAT 通道（需要 `sync:write`），成功后自动重拉快照。

use eframe::egui::{self, RichText};
use crate::app::{App, Cmd};
use crate::extras::{settings_card, settings_control_row, settings_hint, settings_label};
use crate::nos_life::Write;

impl App {
    pub(crate) fn life_settings(&mut self, ui: &mut egui::Ui, ) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("直接编辑 NOS 里的事项、宠物与资产，保存后写回服务器。").size(12.0));
            if ui.button("重新载入").clicked() {
                self.pending.push(Cmd::NosRefresh);
            }
        });
        if let Some(error) = &self.life_edit_error {
            ui.add_space(4.0);
            ui.colored_label(
                egui::Color32::from_rgb(255, 176, 46),
                format!("最近一次保存失败：{error}"),
            );
        }
        if !self.nos_config().ready() {
            settings_hint(ui, "请先在「课表与多端」里配置 NOS 服务器地址与令牌；写操作需要 sync:write 权限。");
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (index, label) in ["事项", "宠物", "资产"].iter().enumerate() {
                let selected = self.life_edit_tab as usize == index;
                let button = egui::Button::new(RichText::new(*label).size(12.5))
                    .fill(if selected {
                        egui::Color32::from_rgb(62, 116, 168)
                    } else {
                        egui::Color32::TRANSPARENT
                    })
                    .stroke(egui::Stroke::NONE);
                if ui.add_sized([76.0, 28.0], button).clicked() {
                    self.life_edit_tab = index as u8;
                }
            }
        });
        ui.add_space(4.0);
        match self.life_edit_tab {
            0 => self.life_edit_matters(ui),
            1 => self.life_edit_pets(ui),
            _ => self.life_edit_assets(ui),
        }
    }

    fn life_edit_matters(&mut self, ui: &mut egui::Ui, ) {
        let matters = self.nos_life.as_ref().map(|life| life.matters.clone()).unwrap_or_default();
        settings_label(ui, "现有事项");
        settings_card(ui, |ui| {
            if matters.is_empty() {
                ui.label("NOS 里还没有事项。");
                return;
            }
            for matter in matters.iter().take(20) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&matter.title).strong());
                    ui.label(RichText::new(format!(
                        "{} · {} · 推进 {}",
                        if matter.due_date.is_empty() { "无日期" } else { &matter.due_date },
                        if matter.done() { "已完成" } else { "推进中" },
                        matter.progress_count.max(0)
                    )).size(11.0));
                    if ui.button("编辑").clicked() {
                        self.matter_draft = crate::nos_life::MatterDraft::from_matter(matter);
                    }
                    let mut next = crate::nos_life::MatterDraft::from_matter(matter);
                    next.status = if matter.done() { "pending" } else { "finished" }.into();
                    if ui.button(if matter.done() { "撤销" } else { "完成" }).clicked() {
                        self.pending.push(Cmd::NosLifeWrite(Write::SaveMatter(next)));
                    }
                    if ui.button("删除").clicked() {
                        self.pending.push(Cmd::NosLifeWrite(Write::DeleteMatter(matter.id.clone())));
                    }
                });
            }
        });

        settings_label(ui, if self.matter_draft.id.is_empty() { "新建事项" } else { "编辑事项" });
        settings_card(ui, |ui| {
            settings_control_row(ui, "标题", 80.0, |ui| {
                ui.add_sized([320.0, 26.0], egui::TextEdit::singleline(&mut self.matter_draft.title))
            });
            settings_control_row(ui, "推进日期", 80.0, |ui| {
                ui.add_sized([140.0, 26.0], egui::TextEdit::singleline(&mut self.matter_draft.due_date)
                    .hint_text("YYYY-MM-DD（可空）"))
            });
            settings_control_row(ui, "说明", 80.0, |ui| {
                ui.add_sized([320.0, 26.0], egui::TextEdit::singleline(&mut self.matter_draft.description))
            });
            settings_control_row(ui, "最新进展", 80.0, |ui| {
                ui.add_sized([320.0, 26.0], egui::TextEdit::singleline(&mut self.matter_draft.progress_note))
            });
            settings_control_row(ui, "追加推进", 80.0, |ui| {
                ui.add_sized([320.0, 26.0], egui::TextEdit::singleline(&mut self.matter_draft.progress_text)
                    .hint_text("填写后保存，会新增一条推进记录"))
            });
            ui.horizontal(|ui| {
                if ui.button("保存事项").clicked() {
                    self.pending.push(Cmd::NosLifeWrite(Write::SaveMatter(self.matter_draft.clone())));
                }
                if ui.button("清空表单").clicked() {
                    self.matter_draft = Default::default();
                }
            });
        });
        settings_hint(ui, "事项不是待办：日期只是「这天要有个交代」的锚点，不设硬截止。");
    }

    fn life_edit_pets(&mut self, ui: &mut egui::Ui, ) {
        let pets = self.nos_life.as_ref().map(|life| life.pets.pets.clone()).unwrap_or_default();
        settings_label(ui, "宠物档案");
        settings_card(ui, |ui| {
            if pets.is_empty() {
                ui.label("NOS 里还没有宠物档案。");
                return;
            }
            for pet in pets.iter().take(20) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&pet.name).strong());
                    ui.label(format!("{} · {}", pet.kind_label(), pet.summary()));
                    if ui.button("编辑").clicked() {
                        self.pet_draft = crate::nos_life::PetDraft::from_pet(pet);
                        self.health_draft.pet_id = pet.id.clone();
                    }
                    if ui.button("记健康").clicked() {
                        self.health_draft.pet_id = pet.id.clone();
                        self.health_draft.name.clear();
                    }
                });
            }
        });

        settings_label(ui, if self.pet_draft.id.is_empty() { "新建宠物" } else { "编辑宠物" });
        settings_card(ui, |ui| {
            settings_control_row(ui, "名字", 80.0, |ui| {
                ui.add_sized([220.0, 26.0], egui::TextEdit::singleline(&mut self.pet_draft.name))
            });
            settings_control_row(ui, "种类", 80.0, |ui| {
                ui.horizontal(|ui| {
                    for (value, label) in [("cat", "猫"), ("dog", "犬"), ("other", "其它")] {
                        if ui.selectable_label(self.pet_draft.species == value, label).clicked() {
                            self.pet_draft.species = value.into();
                        }
                    }
                });
                ui.label("")
            });
            settings_control_row(ui, "品种", 80.0, |ui| {
                ui.add_sized([220.0, 26.0], egui::TextEdit::singleline(&mut self.pet_draft.breed_detail))
            });
            settings_control_row(ui, "生日", 80.0, |ui| {
                ui.add_sized([140.0, 26.0], egui::TextEdit::singleline(&mut self.pet_draft.birthday)
                    .hint_text("YYYY-MM-DD"))
            });
            settings_control_row(ui, "标签", 80.0, |ui| {
                ui.add_sized([220.0, 26.0], egui::TextEdit::singleline(&mut self.pet_draft.tags))
            });
            settings_control_row(ui, "备注", 80.0, |ui| {
                ui.add_sized([320.0, 26.0], egui::TextEdit::singleline(&mut self.pet_draft.remarks))
            });
            ui.horizontal(|ui| {
                if ui.button("保存宠物").clicked() {
                    self.pending.push(Cmd::NosLifeWrite(Write::SavePet(self.pet_draft.clone())));
                }
                if ui.button("清空").clicked() {
                    self.pet_draft = Default::default();
                }
            });
        });

        settings_label(ui, "健康记录");
        settings_card(ui, |ui| {
            settings_control_row(ui, "宠物 ID", 80.0, |ui| {
                ui.add_sized([240.0, 26.0], egui::TextEdit::singleline(&mut self.health_draft.pet_id)
                    .hint_text("点上面「记健康」自动带入"))
            });
            settings_control_row(ui, "类别", 80.0, |ui| {
                ui.horizontal(|ui| {
                    for (value, label) in [("vaccine", "疫苗"), ("deworming", "驱虫"), ("care", "护理"), ("disease", "疾病")] {
                        if ui.selectable_label(self.health_draft.category == value, label).clicked() {
                            self.health_draft.category = value.into();
                        }
                    }
                });
                ui.label("")
            });
            settings_control_row(ui, "名称", 80.0, |ui| {
                ui.add_sized([220.0, 26.0], egui::TextEdit::singleline(&mut self.health_draft.name))
            });
            settings_control_row(ui, "日期", 80.0, |ui| {
                ui.add_sized([140.0, 26.0], egui::TextEdit::singleline(&mut self.health_draft.date)
                    .hint_text("YYYY-MM-DD"))
            });
            if ui.button("保存健康记录").clicked() {
                self.pending.push(Cmd::NosLifeWrite(Write::SaveHealth(self.health_draft.clone())));
            }
        });
    }

    fn life_edit_assets(&mut self, ui: &mut egui::Ui, ) {
        let (accounts, cards, records) = self.nos_life.as_ref().map(|life| {
            (life.assets.accounts.clone(), life.assets.cards.clone(), life.assets.records.clone())
        }).unwrap_or_default();

        settings_label(ui, "账户与卡片");
        settings_card(ui, |ui| {
            for account in accounts.iter().take(10) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&account.name).strong());
                    ui.label(format!("余额 ¥{:.2}", account.effective_balance));
                    if ui.button("编辑").clicked() {
                        self.account_draft = crate::nos_life::AccountDraft {
                            id: String::new(), // NOS 的账户保存接口按 id 判新建；避免覆盖其它字段
                            name: account.name.clone(),
                            group_type: account.group_type.clone(),
                            balance: account.effective_balance,
                            note: String::new(),
                        };
                    }
                });
            }
            for card in cards.iter().take(10) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&card.name).strong());
                    ui.label(format!("净值 ¥{:.2}", card.net_value));
                    if ui.button("编辑").clicked() {
                        self.card_draft = crate::nos_life::CardDraft {
                            id: String::new(),
                            name: card.name.clone(),
                            main_category: card.main_category.clone(),
                            subcategory: String::new(),
                            purchase_date: String::new(),
                            purchase_price: card.net_value.max(0.0),
                            note: String::new(),
                        };
                    }
                });
            }
            if accounts.is_empty() && cards.is_empty() {
                ui.label("NOS 里还没有资产账户或卡片。");
            }
            if !records.is_empty() {
                ui.separator();
                for record in records.iter().rev().take(6) {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} {} ¥{:.2}", record.date, record.category, record.amount));
                        if ui.button("删除流水").clicked() {
                            self.pending.push(Cmd::NosLifeWrite(Write::DeleteRecord(record.id.clone())));
                        }
                    });
                }
            }
        });

        settings_label(ui, if self.account_draft.id.is_empty() { "新增账户" } else { "编辑账户" });
        settings_card(ui, |ui| {
            settings_control_row(ui, "名称", 80.0, |ui| {
                ui.add_sized([220.0, 26.0], egui::TextEdit::singleline(&mut self.account_draft.name))
            });
            settings_control_row(ui, "分组", 80.0, |ui| {
                ui.horizontal(|ui| {
                    for (value, label) in [("fund", "资金"), ("credit", "信用"), ("recharge", "充值"), ("investment", "投资")] {
                        if ui.selectable_label(self.account_draft.group_type == value, label).clicked() {
                            self.account_draft.group_type = value.into();
                        }
                    }
                });
                ui.label("")
            });
            settings_control_row(ui, "初始余额", 80.0, |ui| {
                ui.add(egui::DragValue::new(&mut self.account_draft.balance).speed(10.0))
            });
            if ui.button("保存账户").clicked() {
                self.pending.push(Cmd::NosLifeWrite(Write::SaveAccount(self.account_draft.clone())));
            }
        });

        settings_label(ui, "新增资产卡片");
        settings_card(ui, |ui| {
            settings_control_row(ui, "名称", 80.0, |ui| {
                ui.add_sized([220.0, 26.0], egui::TextEdit::singleline(&mut self.card_draft.name))
            });
            settings_control_row(ui, "大类", 80.0, |ui| {
                ui.horizontal(|ui| {
                    for (value, label) in [("liquid", "流动"), ("fixed", "固定"), ("intangible", "无形"), ("investment", "投资"), ("collectible", "收藏")] {
                        if ui.selectable_label(self.card_draft.main_category == value, label).clicked() {
                            self.card_draft.main_category = value.into();
                        }
                    }
                });
                ui.label("")
            });
            settings_control_row(ui, "购置价", 80.0, |ui| {
                ui.add(egui::DragValue::new(&mut self.card_draft.purchase_price).speed(100.0))
            });
            settings_control_row(ui, "购置日", 80.0, |ui| {
                ui.add_sized([140.0, 26.0], egui::TextEdit::singleline(&mut self.card_draft.purchase_date)
                    .hint_text("YYYY-MM-DD"))
            });
            if ui.button("保存卡片").clicked() {
                self.pending.push(Cmd::NosLifeWrite(Write::SaveCard(self.card_draft.clone())));
            }
        });

        settings_label(ui, "记一笔支出");
        settings_card(ui, |ui| {
            settings_control_row(ui, "日期", 80.0, |ui| {
                ui.add_sized([140.0, 26.0], egui::TextEdit::singleline(&mut self.record_draft.date)
                    .hint_text("YYYY-MM-DD"))
            });
            settings_control_row(ui, "分类", 80.0, |ui| {
                ui.add_sized([180.0, 26.0], egui::TextEdit::singleline(&mut self.record_draft.category))
            });
            settings_control_row(ui, "金额", 80.0, |ui| {
                ui.add(egui::DragValue::new(&mut self.record_draft.amount).speed(1.0))
            });
            settings_control_row(ui, "账户 ID", 80.0, |ui| {
                ui.add_sized([240.0, 26.0], egui::TextEdit::singleline(&mut self.record_draft.account_id)
                    .hint_text("可空；填 NOS 账户 id"))
            });
            if ui.button("保存流水").clicked() {
                self.pending.push(Cmd::NosLifeWrite(Write::SaveRecord(self.record_draft.clone())));
            }
        });
        settings_hint(ui, "账户余额与卡片净值由 NOS 按流水重新推导，岛仔不自己算账。");
    }
}
