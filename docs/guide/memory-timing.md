# 内存时序

内存时序页显示 DDR5 内存的时钟、主次时序、模式设置、SPD 模组规格、PMIC 实时遥测以及处理器电压与温度。本页说明各区域的内容、数据来源与限制。

## 页面内容

顶部概览显示内存频率（MT/s）、MCLK／FCLK／UCLK／BCLK、UCLK 与 MCLK 的同步或分频关系、Gear Down 与 Power Down 状态，以及处理器、平台、主板、BIOS、微码、核心／线程数、总容量与插槽占用。模型名称右侧的状态标记表示数据为实时刷新。

时序区域分为三组，单位均为内存时钟周期：

- **主时序**：tCL、tRCDWR、tRCDRD、tRP、tRAS 与 tRC，主数字下方按当前内存时钟换算为纳秒。
- **刷新与次级时序**：tCWL、tRTP、tWR、tMOD、tREFI、tRFC、tRFC2、tRFCsb、tRRDS／tRRDL、tFAW、tWTRS／tWTRL 及 tRDRD 系列。
- **第三级时序**：tWRWR 系列、tRDWR、tWRRD、tPHY 系列、tMRD、tMODPDA／tMRDPDA、tDLLK、tCSH、tCACSH、tXS、tXP、tPD 与 tCCDL_WR2。

**内存设置**列出 Gear Down、Power Down、激进 Power Down、刷新模式、命令速率、突发控制与长度、DIMM ECC、Bank Group、Nitro、读写前导码与后导码，以及 UCLK 是否高于 FCLK。

**内存条**按插槽显示各模组的容量、厂商与型号、序列号、生产日期、DRAM 厂商与颗粒信息、密度、位宽、Rank、封装、模组类型、高度与厚度、温度等级、SPD 版本与设备、PMIC、热传感器、JEDEC 基准时序、标称电压以及 SPD 实时温度与高低温阈值。温度超过阈值或达到临界值时，状态标记会变为偏高或临界。

**PMIC 供电**按 DIMM 分别列出 VDD、VDDQ、VPP 与内部 LDO 的实时电压和目标值，VIN 输入，W 功耗，A 电流，使能轨、开关频率与温度档；过压、欠压、过流、限流、高温或电源异常时显示告警标签。

**电压与温度**显示处理器 Tctl／Tdie、Die 平均、CCD1／CCD2、CPU VDD、SoC、VDDP、VDDG CCD／IOD、封装与 PPT 功耗、最高频率限制，以及 DRAM 读／写带宽。

## 数据来源与刷新

数据由特权服务通过 PawnIO 模块读取：UMC 时序与处理器温度经 SMN，SPD 与 PMIC 经 SMBus，时钟、电压、功耗与带宽经 SMU PM 表；系统与模组信息来自 SMBIOS、注册表与 SPD。页面每 2 秒自动刷新，也可单击**立即刷新**。

UMC 时序仅对 AMD Zen 4／Zen 5 DDR5 平台提供；其他平台或 DDR4 只显示可用的 SPD、PMIC 与传感器信息，并显示提示条。读取需要已安装 PawnIO 传感器驱动并更新特权服务；以管理员身份运行 ArgusX 时也可直接读取。特权服务版本过旧或未运行时，页面给出对应说明与**前往权限设置**入口。
