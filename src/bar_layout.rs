//! 常驻组件按实际占位排布，并在开关变化时连续补位。
use crate::anim::{smoothstep, Spring};

pub(crate) const CLOCK: usize = 0;
pub(crate) const BATTERY: usize = 1;
pub(crate) const QUOTA: usize = 2;
/// 可独立排列的天气徽标。
pub(crate) const WEATHER: usize = 5;
pub(crate) fn quota_slot(position:usize)->usize {
    if position<3 {QUOTA+position} else {WIDTHS.len()+position-3}
}
pub(crate) const MUSIC: usize = 6;
pub(crate) const FOCUS: usize = 7;
pub(crate) const BELL: usize = 8;
pub(crate) const PET: usize = 9;
/// 网速槽（P3）：固定排在末尾，不参与用户拖动排序，避免扩容 `DEFAULT_ORDER`。
/// 必须追加在 WIDTHS 末尾——`quota_slot()` 用 `WIDTHS.len()` 作动态额度环起点，会自动顺延。
pub(crate) const NETSPEED: usize = 10;
/// 课表槽：显示下一节课（时间 + 课名），固定排在末尾，不参与用户拖动排序。
/// 与 NETSPEED 同一策略 —— 追加在 WIDTHS 末尾，避免扩容 `DEFAULT_ORDER`。
pub(crate) const COURSE: usize = 11;
/// 日程进行中槽：收起时显示正在进行的日程标题，固定排在末尾，不参与拖动排序。
pub(crate) const CALENDAR: usize = 12;
/// 以下四个硬件占用槽与网速/课表/日程一样固定排在末尾；顺序与「页面管理 → 状态组件」一致。
/// 必须追加在 WIDTHS 末尾——`quota_slot()` 用 `WIDTHS.len()` 作动态额度环起点，会自动顺延。
pub(crate) const CPU_INFO: usize = 13;
pub(crate) const GPU_INFO: usize = 14;
pub(crate) const MEMORY_INFO: usize = 15;
pub(crate) const DISK_INFO: usize = 16;
/// 温度槽：显示 ACPI 热区读数（如 71°C），无热区时退回显卡温度，同样固定排在末尾。
pub(crate) const TEMPERATURE: usize = 17;
/// 无线电量按实际读数占位，在所有固定状态槽后追加，避免影响已有的拖拽顺序。
pub(crate) const BLUETOOTH: usize = 18;
/// 天气徽标的基础槽宽；温度文字更长时由 `widen` 补足。
pub(crate) const WEATHER_WIDTH: f32 = 38.0;
/// 网速用简洁格式绘制（↓1.2M ↑300K），固定宽度足够，不撑宽岛体。
pub(crate) const NETSPEED_WIDTH: f32 = 92.0;
/// 课表槽用简洁格式（08:00 高数），固定宽度足够。
pub(crate) const COURSE_WIDTH: f32 = 92.0;
/// 日程进行中槽用简洁格式（进行中 · 周会），固定宽度足够。
pub(crate) const CALENDAR_WIDTH: f32 = 112.0;
/// 硬件占用槽只显示简称与百分号（CPU 42%），固定宽度避免读数变化牵动布局。
pub(crate) const CPU_INFO_WIDTH: f32 = 52.0;
pub(crate) const GPU_INFO_WIDTH: f32 = 52.0;
pub(crate) const MEMORY_INFO_WIDTH: f32 = 60.0;
pub(crate) const DISK_INFO_WIDTH: f32 = 60.0;
/// 温度槽显示「71°C」，固定宽度避免读数变化牵动布局。
pub(crate) const TEMPERATURE_WIDTH: f32 = 52.0;
const WIDTHS: [f32; 19] = [44.0,20.0,27.0,27.0,27.0,WEATHER_WIDTH,14.0,crate::focus_bar::WIDTH,20.0,32.0,NETSPEED_WIDTH,COURSE_WIDTH,CALENDAR_WIDTH,CPU_INFO_WIDTH,GPU_INFO_WIDTH,MEMORY_INFO_WIDTH,DISK_INFO_WIDTH,TEMPERATURE_WIDTH,0.0];

/// 状态组件中固定排在末尾的槽位，顺序与设置页列表保持一致。
pub(crate) const STATUS_TAIL_ORDER: [usize; 8] = [NETSPEED,COURSE,CALENDAR,CPU_INFO,GPU_INFO,MEMORY_INFO,DISK_INFO,TEMPERATURE];

/// 由设置开关换算出的末尾状态槽；单独成组，避免继续给 `Layout` 追加位置参数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusSlots {
    pub net: bool,
    pub course: bool,
    pub calendar: bool,
    pub cpu: bool,
    pub gpu: bool,
    pub memory: bool,
    pub disk: bool,
    pub temperature: bool,
}
impl StatusSlots {
    pub(crate) fn on(self, slot: usize) -> bool {
        match slot {
            NETSPEED => self.net,
            COURSE => self.course,
            CALENDAR => self.calendar,
            CPU_INFO => self.cpu,
            GPU_INFO => self.gpu,
            MEMORY_INFO => self.memory,
            DISK_INFO => self.disk,
            TEMPERATURE => self.temperature,
            _ => false,
        }
    }
}

pub(crate) const DEFAULT_ORDER: [usize;7]=[BATTERY,PET,CLOCK,WEATHER,QUOTA,MUSIC,FOCUS];
pub(crate) fn valid_order(order:&[usize])->bool {
    order.len()==DEFAULT_ORDER.len() && DEFAULT_ORDER.iter().all(|slot|order.contains(slot))
}

/// 本机与同步设置共用旧版迁移。原先天气随时钟一起拖动，空列表表示使用默认排列。
pub(crate) fn normalize_order(mut order: Vec<usize>) -> Option<Vec<usize>> {
    if order.len() == DEFAULT_ORDER.len() - 1 && !order.contains(&WEATHER) {
        let clock = order.iter().position(|slot| *slot == CLOCK)?;
        order.insert(clock + 1, WEATHER);
    }
    (order.is_empty() || valid_order(&order)).then_some(order)
}

pub(crate) fn animations_enabled()->bool {
    #[cfg(windows)] {
        static ENABLED:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
        *ENABLED.get_or_init(||{
            use windows::Win32::{Foundation::BOOL,UI::WindowsAndMessaging::*};
            let mut enabled=BOOL(1);
            unsafe {let _=SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION,0,Some((&mut enabled as *mut BOOL).cast()),SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));}
            enabled.as_bool()
        })
    }
    #[cfg(not(windows))] {true}
}

#[derive(Clone, Debug)]
pub(crate) struct Layout {
    pub width: f32,
    pub x: Vec<Option<f32>>,
    pub widths:Vec<f32>,
    quotas:usize,
}

impl Layout {
    /// 保持原有 7 参数签名，避免改动全部现有调用点（含 UI 回归测试）。
    pub fn new(battery:bool,quotas:usize,music:bool,focus:bool,bell:bool,pet:bool,weather:bool)->Self {
        Self::with_status_slots(battery,quotas,music,focus,bell,pet,weather,StatusSlots::default())
    }
    /// 带网速槽与课表槽的排布；`net=false`、`course=false` 时与 `new` 完全一致。
    pub fn with_net(battery:bool,quotas:usize,music:bool,focus:bool,bell:bool,pet:bool,weather:bool,net:bool,course:bool)->Self {
        Self::with_status_slots(battery,quotas,music,focus,bell,pet,weather,StatusSlots{net,course,..Default::default()})
    }
    /// 在 `with_net` 基础上追加「进行中日程」槽；`calendar=false` 时与 `with_net` 完全一致。
    pub fn with_status(battery:bool,quotas:usize,music:bool,focus:bool,bell:bool,pet:bool,weather:bool,net:bool,course:bool,calendar:bool)->Self {
        Self::with_status_slots(battery,quotas,music,focus,bell,pet,weather,StatusSlots{net,course,calendar,..Default::default()})
    }
    /// 所有由状态组件开关控制的末尾槽；`status` 全关时与 `new` 完全一致。
    pub fn with_status_slots(battery:bool,quotas:usize,music:bool,focus:bool,bell:bool,pet:bool,weather:bool,status:StatusSlots)->Self {
        fn place(cursor:&mut f32,width:f32)->f32 {let x=*cursor+width/2.0;*cursor+=width+12.0;x}
        let mut widths=WIDTHS.to_vec(); widths.resize(WIDTHS.len()+quotas.saturating_sub(3),27.0);
        let mut x=vec![None;widths.len()];let mut cursor=16.0;
        let count=quotas;
        let order=if battery {[BATTERY,CLOCK,QUOTA]}else{[QUOTA,CLOCK,BATTERY]};
        for slot in order {
            match slot {
                BATTERY if battery=>x[slot]=Some(place(&mut cursor,WIDTHS[slot])),
                CLOCK=>{
                    if pet {x[PET]=Some(place(&mut cursor,WIDTHS[PET]));}
                    x[slot]=Some(place(&mut cursor,WIDTHS[slot]));
                    if weather {x[WEATHER]=Some(place(&mut cursor,WIDTHS[WEATHER]));}
                },
                QUOTA if count>0=>{
                    let width=count as f32*27.0+(count-1) as f32*7.0;
                    let left=place(&mut cursor,width)-width/2.0;
                    for i in 0..count {x[quota_slot(i)]=Some(left+13.5+i as f32*34.0);}
                },
                _=>{},
            }
        }
        let tail=[(MUSIC,music&&!bell),(FOCUS,focus),(BELL,bell)]
            .into_iter()
            .chain(STATUS_TAIL_ORDER.into_iter().map(|slot|(slot,status.on(slot))));
        for (slot,on) in tail {
            if on {x[slot]=Some(place(&mut cursor,WIDTHS[slot]));}
        }
        let width=cursor-12.0+16.0;
        for value in x.iter_mut().flatten() {*value-=width/2.0;}
        Self {width:width.max(96.0),x,widths,quotas}
    }
    pub fn quota_slots(&self)->impl Iterator<Item=usize> { (0..self.quotas).map(quota_slot) }
    pub fn append_wireless(&mut self, width: f32, limit: f32) {
        let extra = width + 12.0;
        if width <= 0.0 || self.width + extra > limit { return; }
        for x in self.x.iter_mut().flatten() { *x -= extra / 2.0; }
        self.width += extra;
        self.widths[BLUETOOTH] = width;
        self.x[BLUETOOTH] = Some((self.width - width) / 2.0 - 16.0);
    }
    /// 把某个槽加宽 extra：其余槽对称让位并记入总宽。点数文字、时段时钟、天气温度共用。
    pub fn widen(&mut self,slot:usize,extra:f32){
        if extra>0.0 {self.resize(slot,extra);}
    }
    fn resize(&mut self,slot:usize,extra:f32) {
        let Some(center)=self.x.get(slot).copied().flatten() else {return;};
        for (i,x) in self.x.iter_mut().enumerate(){if i!=slot{if let Some(x)=x{*x+=if *x<center{-extra/2.0}else{extra/2.0};}}}
        self.widths[slot]+=extra;
        self.width=if self.width<=96.0 && self.x.iter().flatten().count()==1 {
            (self.widths[slot]+32.0).max(96.0)
        }else{(self.width+extra).max(96.0)};
    }
    pub fn balance_tail(&mut self,position:usize,extra:f32){self.widen(quota_slot(position),extra);}
    pub fn widen_clock(&mut self, extra:f32) {self.widen(CLOCK,extra);}
    pub(crate) fn set_clock_width(&mut self,width:f32){
        self.resize(CLOCK,width-self.widths[CLOCK]);
    }
    pub(crate) fn hide_clock(&mut self) {
        let Some(center)=self.x[CLOCK].take() else{return;};
        let removed=self.widths[CLOCK]+12.0;
        self.width=(self.width-removed).max(96.0);
        for x in self.x.iter_mut().flatten() {*x+=if *x<center {removed/2.0}else{-removed/2.0};}
    }
    pub fn reorder(&mut self,order:&[usize]) {
        if !valid_order(order){return;}
        let original=self.x.clone();
        // 保留最小宽度下的额外边距，只有时间或日期时也应居中。
        let mut cursor=original.iter().enumerate().filter_map(|(i,x)|x.map(|x|x-self.widths[i]/2.0)).fold(f32::INFINITY,f32::min);
        // 铃铛与状态组件末尾槽不参与用户排序，但必须随重排重新落位，避免与前面的槽重叠。
        // 末尾槽顺序取 STATUS_TAIL_ORDER，始终与设置页状态组件列表一致。
        for slot in order.iter().copied().chain(std::iter::once(BELL)).chain(STATUS_TAIL_ORDER).chain([BLUETOOTH]) {
            let slots:Vec<usize>=if slot==QUOTA{self.quota_slots().collect()}else{vec![slot]};
            let left=slots.iter().filter_map(|&i|original[i].map(|x|x-self.widths[i]/2.0)).fold(f32::INFINITY,f32::min);
            let right=slots.iter().filter_map(|&i|original[i].map(|x|x+self.widths[i]/2.0)).fold(f32::NEG_INFINITY,f32::max);
            if !left.is_finite(){continue;}
            for i in slots {if let Some(x)=original[i]{self.x[i]=Some(cursor+x-left);}}
            cursor+=right-left+12.0;
        }
    }
    /// 圆环换边经过时钟时，暂时淡出时钟，避免移动中相互遮挡。
    pub fn clearance(&self,slot:usize)->f32 {
        let Some(x)=self.x[slot] else{return 0.0;};
        let distance=self.quota_slots().filter_map(|i|self.x[i].map(|other|(other-x).abs()-(self.widths[i]-27.0)/2.0)).fold(f32::INFINITY,f32::min);
        let quota=if slot==CLOCK {smoothstep(34.0,44.0,distance)}else{smoothstep(22.0,34.0,distance)};
        quota*self.pet_clearance(slot)
    }
    /// 调整日期宽度或拖动排序时，避让包括末尾状态槽在内的相邻组件。
    pub(crate) fn date_group_clearance(&self)->f32 {
        let Some(x)=self.x[CLOCK] else{return 0.0;};
        let gap=self.x.iter().enumerate().filter(|(slot,_)|*slot!=CLOCK)
            .filter_map(|(slot,other)|other.map(|other|(other-x).abs()-(self.widths[slot]+self.widths[CLOCK])/2.0))
            .fold(f32::INFINITY,f32::min);
        smoothstep(1.0,6.5,gap)
    }
    pub fn pet_clearance(&self,slot:usize)->f32 {
        match (self.x[slot],self.x[PET]) {
            (Some(x),Some(pet))=>smoothstep(self.widths[slot]/2.0+14.0,self.widths[slot]/2.0+24.0,(x-pet).abs()),
            _=>1.0,
        }
    }
}

pub(crate) struct Motion {
    pub target: Layout,
    positions: Vec<Spring>,
    initialized: bool,
}
impl Default for Motion {
    fn default()->Self {Self {target:Layout::new(false,0,false,false,false,false,false),positions:vec![Spring::new(0.0,360.0,0.76);11],initialized:false}}
}
impl Motion {
    pub fn step(&mut self,target:Layout,dt:f32,animate:bool) {
        self.positions.resize(target.x.len(),Spring::new(0.0,360.0,0.76));
        for (i,x) in target.x.iter().enumerate() {
            if let Some(x)=x {
                let spring=&mut self.positions[i];spring.target=*x;
                if !self.initialized || self.target.x.get(i).copied().flatten().is_none() || !animate {spring.snap(*x);}else{spring.step(dt);}
            }
        }
        self.target=target;self.initialized=true;
    }
    pub fn current(&self)->Layout {
        let mut layout=self.target.clone();
        for (i,x) in layout.x.iter_mut().enumerate() {if x.is_some(){*x=Some(self.positions[i].pos);}}
        layout
    }
    pub fn position(&self,slot:usize)->f32 {self.positions[slot].pos}
    pub fn settled(&self)->bool {self.target.x.iter().enumerate().all(|(i,x)|x.is_none()||self.positions[i].settled(100.0))}
}

#[cfg(test)]
mod tests {
    #[test]
    fn wireless_is_last_after_status_and_dynamic_quota_slots() {
        let mut layout = Layout::with_net(true, 5, true, false, false, true, true, true, false);
        let original = layout.width;
        layout.append_wireless(82.0, original + 90.0);
        assert_eq!(layout.width, original);
        assert_eq!(layout.x[BLUETOOTH], None);
        layout.append_wireless(82.0, original + 100.0);
        layout.reorder(&DEFAULT_ORDER);
        let left = layout.x[BLUETOOTH].unwrap() - 41.0;
        for (slot, x) in layout.x.iter().enumerate() {
            if slot != BLUETOOTH { assert!(x.is_none_or(|x| x + layout.widths[slot] / 2.0 <= left - 11.9)); }
        }
        assert_ne!(quota_slot(3), BLUETOOTH);
    }
    #[test]
    fn netspeed_slot_sits_at_the_end_without_shifting_other_components() {
        use super::*;
        let base = Layout::new(true, 3, true, true, false, true, false);
        let with_net = Layout::with_net(true, 3, true, true, false, true, false, true, false);
        assert!(base.x[NETSPEED].is_none());
        assert!(with_net.x[NETSPEED].is_some());
        assert!((with_net.width - base.width - NETSPEED_WIDTH - 12.0).abs() < 0.01);
        let mut reordered = with_net.clone();
        reordered.reorder(&DEFAULT_ORDER);
        assert!(reordered.x[NETSPEED].is_some(), "重排后网速槽仍须就位");
        assert!(reordered.width < crate::app::WIN_W);
    }

    #[test]
    fn course_slot_sits_after_netspeed_and_survives_reorder() {
        use super::*;
        let base = Layout::new(true, 3, true, true, false, true, false);
        let with_course = Layout::with_net(true, 3, true, true, false, true, false, false, true);
        assert!(base.x[COURSE].is_none(), "默认不显示课表槽");
        assert!(with_course.x[COURSE].is_some(), "启用后课表槽须就位");
        assert!((with_course.width - base.width - COURSE_WIDTH - 12.0).abs() < 0.01);
        let mut reordered = with_course.clone();
        reordered.reorder(&DEFAULT_ORDER);
        assert!(reordered.x[COURSE].is_some(), "重排后课表槽仍须就位");
        // 网速与课表同时开启时，两个槽不能重叠。
        let both = Layout::with_net(true, 3, true, true, false, true, false, true, true);
        let mut reordered = both.clone();
        reordered.reorder(&DEFAULT_ORDER);
        let net = reordered.x[NETSPEED].expect("网速槽");
        let course = reordered.x[COURSE].expect("课表槽");
        assert!(
            (net - course).abs() >= (NETSPEED_WIDTH + COURSE_WIDTH) / 2.0,
            "网速与课表槽不能重叠：net={net} course={course}"
        );
        assert!(reordered.width < crate::app::WIN_W);
    }

    #[test]
    fn calendar_status_slot_sits_after_course_and_survives_reorder() {
        use super::*;
        let base = Layout::new(true, 3, true, true, false, true, false);
        let with_status = Layout::with_status(true, 3, true, true, false, true, false, false, false, true);
        assert!(base.x[CALENDAR].is_none(), "默认不显示进行中日程槽");
        assert!(with_status.x[CALENDAR].is_some(), "启用后日程槽须就位");
        assert!((with_status.width - base.width - CALENDAR_WIDTH - 12.0).abs() < 0.01);
        let mut reordered = with_status.clone();
        reordered.reorder(&DEFAULT_ORDER);
        assert!(reordered.x[CALENDAR].is_some(), "重排后日程槽仍须就位");
        let all = Layout::with_status(true, 3, true, true, false, true, false, true, true, true);
        let mut reordered = all.clone();
        reordered.reorder(&DEFAULT_ORDER);
        let last = [NETSPEED, COURSE, CALENDAR].map(|slot| reordered.x[slot].expect("末尾槽"));
        assert!(last[0] < last[1] && last[1] < last[2], "三个末尾槽须依网速→课表→日程排序：{last:?}");
    }

    #[test]
    fn hardware_status_slots_follow_the_settings_order_and_survive_reorder() {
        use super::*;
        let base = Layout::new(true, 3, true, true, false, true, false);
        for slot in [CPU_INFO, GPU_INFO, MEMORY_INFO, DISK_INFO] {
            assert!(base.x[slot].is_none(), "默认不显示硬件状态槽：{slot}");
        }
        let all = Layout::with_status_slots(
            true, 3, true, true, false, true, false,
            StatusSlots { net: true, course: true, calendar: true, cpu: true, gpu: true, memory: true, disk: true, temperature: true },
        );
        for slot in STATUS_TAIL_ORDER {
            assert!(all.x[slot].is_some(), "启用后状态槽须就位：{slot}");
        }
        let mut reordered = all.clone();
        reordered.reorder(&DEFAULT_ORDER);
        let positions: Vec<_> = STATUS_TAIL_ORDER.map(|slot| reordered.x[slot].expect("末尾槽")).to_vec();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "末尾槽须按设置列表顺序排列：{positions:?}");
        let mut boxes: Vec<_> = reordered.x.iter().enumerate().filter_map(|(i, x)| x.map(|x| (x - reordered.widths[i] / 2.0, x + reordered.widths[i] / 2.0))).collect();
        boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(boxes.windows(2).all(|pair| pair[1].0 - pair[0].1 >= 6.9), "状态组件不能重叠：{reordered:?}");
    }

    use super::*;
    #[test]
    fn resident_date_and_weather_keep_their_spacing_with_status_slots() {
        let order=[WEATHER,FOCUS,MUSIC,QUOTA,CLOCK,PET,BATTERY];
        let status=StatusSlots{net:true,course:true,calendar:true,cpu:true,gpu:true,memory:true,disk:true,temperature:true};
        for order in [DEFAULT_ORDER,order] {for count in [0,5] {for width in [31.0,105.0,162.0] {
            let mut layout=Layout::with_status_slots(true,count,true,true,false,true,true,status);
            layout.reorder(&order);
            layout.widen(WEATHER,18.0);
            layout.set_clock_width(width);
            assert_eq!(layout.widths[CLOCK],width);
            assert_eq!(layout.date_group_clearance(),1.0);
            let before=layout.width;
            for hidden in [false,true] {
                if hidden {
                    layout.hide_clock();
                    layout.hide_clock();
                    assert!(layout.x[CLOCK].is_none());
                    assert_eq!(layout.width,before-width-12.0);
                }
                assert!(layout.x[WEATHER].is_some());
                let boxes:Vec<_>=order.into_iter().chain(STATUS_TAIL_ORDER)
                    .flat_map(|slot|if slot==QUOTA{layout.quota_slots().collect()}else{vec![slot]})
                    .filter_map(|i|layout.x[i].map(|x|(x-layout.widths[i]/2.0,x+layout.widths[i]/2.0))).collect();
                assert!(boxes.windows(2).all(|pair|pair[1].0-pair[0].1>=6.9));
                assert!(boxes.last().unwrap().1<=layout.width/2.0-15.9);
            }
        }}}
    }
    #[test]
    fn resident_date_or_clock_alone_stays_centered_at_minimum_width() {
        let mut layout=Layout::new(false,0,false,false,false,false,false);
        layout.reorder(&DEFAULT_ORDER);
        for width in [44.0,31.0,162.0] {
            layout.set_clock_width(width);
            assert_eq!(layout.width,(width+32.0).max(96.0));
            assert_eq!(layout.x[CLOCK],Some(0.0));
        }
        layout.hide_clock();
        assert_eq!(layout.width,96.0);
        assert!(layout.x.iter().all(Option::is_none));
    }
    #[test] fn deepseek_balance_follows_more_and_never_overlaps(){
        for order in [DEFAULT_ORDER,[FOCUS,MUSIC,QUOTA,CLOCK,WEATHER,PET,BATTERY]] {for quotas in 1..=6 {for battery in [false,true]{
            let mut layout=Layout::new(battery,quotas,true,true,false,true,false);layout.reorder(&order);layout.balance_tail(quotas-1,76.0);layout.widen_clock(40.0);
            let mut boxes:Vec<_>=layout.x.iter().enumerate().filter_map(|(i,x)|x.map(|x|{let width=layout.widths[i];(x-width/2.0,x+width/2.0)})).collect();boxes.sort_by(|a,b|a.0.total_cmp(&b.0));
            assert!(boxes.windows(2).all(|p|p[1].0-p[0].1>=6.9));assert!(boxes.last().unwrap().1<=layout.width/2.0-15.9);
            assert!(layout.width<crate::app::WIN_W);
        }}}
    }
    #[test]
    fn clock_12h_keeps_components_separate_in_custom_orders(){
        for order in [DEFAULT_ORDER,[FOCUS,MUSIC,QUOTA,CLOCK,WEATHER,PET,BATTERY]] {
            for quotas in 0..=5 {
                let mut layout=Layout::new(true,quotas,true,true,false,true,false);
                layout.reorder(&order);layout.widen_clock(40.0);
                let mut boxes:Vec<_>=layout.x.iter().enumerate().filter_map(|(i,x)|x.map(|x|{
                    let width=layout.widths[i];
                    (x-width/2.0,x+width/2.0)
                })).collect();
                boxes.sort_by(|a,b|a.0.total_cmp(&b.0));
                assert!(boxes.windows(2).all(|p|p[1].0-p[0].1>=6.9));
                assert!(boxes.first().unwrap().0>=-layout.width/2.0+15.9);
                assert!(boxes.last().unwrap().1<=layout.width/2.0-15.9);
            }
        }
    }
    #[test]
    fn custom_order_preserves_groups_and_hidden_positions(){
        assert!(!valid_order(&[0,0,2,6,7,9]));
        assert!(!valid_order(&[0,1,2]));
        let order=[FOCUS,MUSIC,QUOTA,CLOCK,WEATHER,PET,BATTERY];
        for battery in [false,true]{for count in 0..=5 {
            let mut layout=Layout::new(battery,count,true,true,false,true,false);
            let width=layout.width;layout.reorder(&order);
            assert_eq!(layout.width,width);
            let positions:Vec<_>=order.iter().filter_map(|i|layout.x[*i]).collect();
            assert!(positions.windows(2).all(|p|p[0]<p[1]));
            if count>1 {assert_eq!(layout.x[QUOTA+1].unwrap()-layout.x[QUOTA].unwrap(),34.0);}
            let mut boxes:Vec<_>=layout.x.iter().enumerate().filter_map(|(i,x)|x.map(|x|(x-layout.widths[i]/2.0,x+layout.widths[i]/2.0))).collect();
            boxes.sort_by(|a,b|a.0.total_cmp(&b.0));
            assert!(boxes.windows(2).all(|p|p[1].0-p[0].1>=6.9));
        }}
    }
    #[test]
    fn every_component_combination_fits_without_overlaps(){
        for quotas in 0..=8 {for battery in [false,true] {for music in [false,true] {for focus in [false,true] {for bell in [false,true] {for pet in [false,true] {for weather in [false,true] {
            let layout=Layout::new(battery,quotas,music,focus,bell,pet,weather);
            let mut boxes:Vec<_>=layout.x.iter().enumerate().filter_map(|(i,x)|x.map(|x|(x-layout.widths[i]/2.0,x+layout.widths[i]/2.0))).collect();
            boxes.sort_by(|a,b|a.0.total_cmp(&b.0));
            assert_eq!(layout.quota_slots().count(),quotas);
            assert!(boxes.first().unwrap().0>=-layout.width/2.0+15.9);
            assert!(boxes.last().unwrap().1<=layout.width/2.0-15.9);
            assert!(boxes.windows(2).all(|pair|pair[1].0-pair[0].1>=6.9),"组件不能挤在一起：{layout:?}");
            assert_eq!(layout.clearance(CLOCK),1.0);
        }}}}}}}
    }
    #[test]
    fn weather_defaults_after_the_clock_and_preserves_custom_spacing(){
        for order in [DEFAULT_ORDER,[FOCUS,MUSIC,QUOTA,CLOCK,WEATHER,PET,BATTERY],[QUOTA,MUSIC,CLOCK,WEATHER,PET,FOCUS,BATTERY]] {
            for quotas in 0..=3 {for battery in [false,true] {
                let mut layout=Layout::new(battery,quotas,true,true,false,true,true);
                layout.reorder(&order);
                let (clock,weather)=match (layout.x[CLOCK],layout.x[WEATHER]) {(Some(c),Some(w))=>(c,w),_=>panic!("时钟与天气都应就位：{layout:?}")};
                assert!(weather>clock+22.0+6.9,"天气应紧跟时钟右侧：时钟 {clock}，天气 {weather}");
                // 相邻排列的时钟与天气保持标准组件间距。
                assert!((weather-clock-(38.0+44.0)/2.0-12.0).abs()<0.01);
                let mut boxes:Vec<_>=layout.x.iter().enumerate().filter_map(|(i,x)|x.map(|x|(x-layout.widths[i]/2.0,x+layout.widths[i]/2.0))).collect();
                boxes.sort_by(|a,b|a.0.total_cmp(&b.0));
                assert!(boxes.windows(2).all(|p|p[1].0-p[0].1>=6.9));
                assert!(boxes.last().unwrap().1<=layout.width/2.0-15.9);
                assert!(layout.clearance(WEATHER)>0.99,"天气与额度环不应对撞：{layout:?}");
            }}
        }
    }
    #[test]
    fn weather_chip_widens_symmetrically_without_overlaps(){
        let mut layout=Layout::new(true,3,true,true,false,true,true);
        let before=layout.x.clone();
        layout.widen(WEATHER,18.0);
        assert!((layout.widths[WEATHER]-56.0).abs()<0.01);
        for (slot,x) in layout.x.iter().enumerate() {
            match (slot,x) {
                (crate::bar_layout::WEATHER,Some(_))=>{},
                (_,Some(x))=>assert!((*x-before[slot].unwrap()).abs()>8.0,"其余槽位应被推开：{slot}"),
                (_,None)=>{},
            }
        }
        let mut boxes:Vec<_>=layout.x.iter().enumerate().filter_map(|(i,x)|x.map(|x|(x-layout.widths[i]/2.0,x+layout.widths[i]/2.0))).collect();
        boxes.sort_by(|a,b|a.0.total_cmp(&b.0));
        assert!(boxes.windows(2).all(|p|p[1].0-p[0].1>=6.9));
        // 未就位的槽位调用 widen 应是空操作。
        let mut empty=Layout::new(true,0,true,true,false,true,false);
        let width=empty.width;empty.widen(WEATHER,20.0);
        assert_eq!(empty.width,width);
    }
    #[test]
    fn replacing_battery_moves_continuously_and_supports_an_instant_state(){
        let before=Layout::new(true,1,true,false,false,true,false);let after=Layout::new(false,1,true,false,false,true,false);
        let mut motion=Motion::default();motion.step(before.clone(),0.0,true);
        motion.step(after.clone(),1.0/60.0,true);let mid=motion.current().x[QUOTA].unwrap();
        assert!(mid<before.x[QUOTA].unwrap()&&mid>after.x[QUOTA].unwrap());
        for _ in 0..120 {motion.step(after.clone(),1.0/60.0,true);}
        assert!((motion.current().x[QUOTA].unwrap()-after.x[QUOTA].unwrap()).abs()<0.01);
        motion.step(before.clone(),1.0/60.0,false);assert_eq!(motion.current().x,before.x);
    }
}
