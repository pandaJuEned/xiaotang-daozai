# 传感器能力清单与未接入项

记录岛仔（Windows）系统监控里**已经接入**与**评估后暂不接入**的传感器，以及每条的实测依据。
新增传感器前先看这里，避免重复蹚已经走不通的路。

所有数字来自 2026-11-18 在开发机（ASUS 桌面主板 / Ryzen 5 3600X / RTX 5060 Ti / Windows 11 25H2 26200）上的实测。

## 当前采集来源

| 指标 | 数据源 | 代码位置 | 备注 |
|---|---|---|---|
| CPU 占用 / 内存 | `GetSystemTimes`、`GlobalMemoryStatusEx` | `monitor_win.rs` | 无外部依赖 |
| 网速 | `GetIfTable2`（64 位计数器） | `monitor_win.rs` | 修掉了 32 位回绕 |
| GPU 占用与引擎 | DXGI、PDH、D3DKMT | `performance/windows.rs` | 按适配器和引擎汇总各进程占用，取最忙引擎 |
| 磁盘占用 / CPU 频率 | PDH、Windows 电源 API | `monitor_win.rs` | `PhysicalDisk`、`CallNtPowerInformation` |
| 显卡温度、功耗、显存 | Windows 驱动、NVML、采集器 | `performance/windows.rs`、`monitor_gpu.rs` | 仅合并同一适配器的读数 |
| CPU 温度、功耗 | PawnIO 或运行中的 Core Temp | `performance/windows/` | 启动 PawnIO 助手时需要确认 Windows 授权 |
| ACPI 热区温度 | PDH `\Thermal Zone Information(*)\High Precision Temperature` | `monitor_win.rs` | 桌面主板通常是 0 个热区 |
| ACPI 热区（提权助手补充） | WMI `root\WMI:MSAcpi_ThermalZoneTemperature` | `monitor_wmi.rs` + `monitor_elevated.rs` | 设置里「深度传感器」开关，默认关 |
| 电池 / 交流状态 / 充放电功率 | WinRT 电池报告 + `GetSystemPowerStatus` | `monitor_win.rs` | 桌面无电池时全为 `--` |

补充两点实现细节：

- **WMI COM 必须设代理空白**：不调 `CoSetProxyBlanket`（`AUTHN_WINNT=10`、`RPC_C_IMP_LEVEL_IMPERSONATE`）时，
  `IEnumWbemClassObject::Next` 会返回 `0x80041003`（访问被拒），而 `ConnectServer` 本身是成功的，很容易误判成"没有数据"。
- **提权助手不是必需的**：主体刻意不申请管理员，需要提权的读数由 `--elevated-sensors <父进程PID>` 助手进程写 JSON 文件，
  主体只读文件（20 秒过期）。父进程存活判断里，`OpenProcess` 失败只有 `ERROR_INVALID_PARAMETER(87)` 才算父进程没了，
  `ACCESS_DENIED(5)` 说明进程还在（提权子系统看非提权父进程就是这种情况）。

## 未接入：磁盘温度

三条路都试过，结论是**当前不接入**。

### 1. `IOCTL_STORAGE_QUERY_PROPERTY` + `StorageDeviceTemperatureProperty(22)`

对 `\\.\PhysicalDrive0..2` 直接查询，三块盘全部返回 `ERROR_INVALID_FUNCTION(1)`；
同一路径下 `StorageDeviceProperty(0)` 查询正常（返回 396 字节），说明 IOCTL 管道本身没问题，
是这台机器的 stornvme/ata 驱动没有实现温度属性。换机器可能可用，但不可依赖。

### 2. WMI COM：`MSFT_PhysicalDiskToStorageReliabilityCounter`

`root\Microsoft\Windows\Storage` 命名空间的可靠性计数器（温度、通电小时、磨损）**只实现了 MI 接口**，WMI COM 侧拿不到：

- `SELECT * FROM MSFT_StorageReliabilityCounter` → 0 条（不支持枚举）
- 关联类 `MSFT_PhysicalDiskToStorageReliabilityCounter` 枚举 → 0 条
- 磁盘实例的 `__PATH` → 空字符串（只有自定义 `ObjectId`）
- `ASSOCIATORS OF {...}` 各种路径写法 → `0x8004103A`（对象路径无效）/ `0x80041017`（查询无效）

`Get-PhysicalDisk | Get-StorageReliabilityCounter` 能读到（CN700 44°C、WD40EZRZ 32°C、WD3200AAJS 33°C），
是因为 PowerShell 走的是 **MI API**，不是 WMI COM。

### 3. `root\wmi:MSStorageDriver_ATAPISmartData`

非提权可枚举（2 块 SATA 盘，`VendorSpecific` 362 字节），能解析 SMART 属性 194 拿温度；
但 **NVMe 不出现在这个类里**（系统盘 CN700 就读不到），且解析 SMART 原始属性属于长期维护负担，故未采用。

### 如果以后要做：两条路的实测成本

| | 自己接 MI API | HWiNFO 共享内存 |
|---|---|---|
| 端到端耗时 | 423 ms/轮（3 块盘，CIM cmdlet 含往返延迟） | 读共享内存，微秒级 |
| 提供程序 / 进程 CPU | **65 ms/轮**（WmiPrvSE，约 22 ms/盘） | 0.2~0.5%（单核，2 秒轮询、全量传感器，经验值） |
| 内存 | `WmiPrvSE.exe` WS 24.6 MB（`private` 8 MB） | HWiNFO64 约 25~60 MB（经验值） |
| 权限 | 零提权 | 首次需管理员加载内核驱动 |
| 能拿到 | 只有磁盘温度 | CPU 每核温度/电压/功率、主板、风扇、盘温（完整超集） |
| 稳定性 | 无外部依赖 | 免费版共享内存 **12 小时后自动失效**，需手动再勾选 |
| 开发成本 | 高：MI 是 C ABI，Rust 无绑定，结构体布局要自己对齐，约 300~500 行 unsafe | 中：固定结构体 + 版本校验，约 150 行，但要处理未安装/已失效/版本不匹配三种降级 |

盘温按 30~60 秒采一次即可，折算到单核平均约 **0.15%~0.3%**，资源上两条路都能接受；
真正的差别是 **MI 只能补盘温，HWiNFO 能补 CPU 温度/功率/风扇**。

## CPU 封装温度和功耗

主程序优先使用本次启动的 [独立采集器](../tools/cpu-temperature-probe/README.md) 发布的有效结果。Intel 优先读取 CPU Package，AMD 优先读取 Tdie。采集器不会安装驱动，只有用户点击启动并确认 Windows 授权后才会运行。CPU 样本超过 4 秒即失效，功耗缺样时短暂保留最近的有效值。

未启动助手或读数不可用时，岛仔尝试读取 Core Temp 的共享内存，显示最高核心温度。ACPI 热区单独保留为机身读数。多显卡情况下，无法匹配设备的功耗留空。进程排行仅在本机详情页按需统计，退出详情后停止采样。
