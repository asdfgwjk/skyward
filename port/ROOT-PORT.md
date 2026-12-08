# 移植 Root 安装器（Kinaxie/skyward `974fdf43`）

## 源（已下载）
`/root/a2/kinaxie/skyward-main`

## 要搬的文件

| 源 | 行数 | 作用 |
|---|---|---|
| `crates/skyward-root`（已裁剪搬完，提交 52304dc） | — | 8 个 KMI、ksud、许可证 |
| `crates/skyward/src/root.rs` | 854 | stock 备份、调 ksud patcher、写 boot/init_boot、互斥、恢复、在线取最新、记录 `Skyward/root/*.conf` |
| `crates/skyward/src/modules.rs` | 433 | `/data/adb/modules` 与 `modules_update` 的读、启停、卸载、装 zip（worker） |
| `crates/skyward-ui/src/app/magisk.rs` | 89 | 状态类型：KernelSuStatus/KmiRow/MagiskStatus 与页面的到达 |
| `crates/skyward-ui/src/app/modules.rs` | 94 | ModuleRow、模块动作与 Effects |
| `crates/skyward-ui/src/pages.rs`（新增部分） | ~700 | Screen::KernelSu / KernelSuModule / ChooseKo / Magisk / Modules / ModuleInfo / Root |
| `crates/skyward/src/ui.rs`（新增部分） | ~200 | 页面 effect 的接线、worker 轮询、auto_root 更新后补丁 |
| `crates/skyward-install/src/image.rs` | 35 | `ramdisk_holds` 探测 patched ramdisk（kernelsu.ko / .backup/.magisk） |
| `crates/skyward-config` | — | `[root]` 无配置；`AutoRoot` 在 UI state |

## 依赖差异（搬之前先解决）

1. `root.rs` 使用 `skyward_install::{ImageKind, Ramdisk}` —— 我们 0.5.2 的 install crate 里 `Ramdisk` 是否存在？要核对（`crates/skyward-install/src/image.rs`）。
2. `root.rs` 依赖 `skyward_ui::app::{KernelSuStatus, KmiRow, KernelSuStage, KernelSuEnd, MagiskStatus}` —— 要先把 `magisk.rs`/`modules.rs` 的类型声明并进我们的 `app/mod.rs`。
3. 我们的 `pages.rs`/`state.rs`/`mod.rs` 已大幅改动（锁屏/控制中心/IME），不能整文件覆盖，只合函数与枚举成员。
4. `skyward-root::manager()/magisk()` 已改为 `Option`（不随包带 APK），`root.rs` 里读取管理器 APK 的地方要改成从 `/sdcard/Skyward/KernelSU.apk` / `Magisk.apk` 读并校验。

## 分步（每步编译+测试+出镜像）

1. **类型与状态**：并 `magisk.rs`、`modules.rs` 的类型；`State` 增 `kernel_su/magisk/modules/auto_root/module_at/kernel_su_ko` 等字段；`Action` 增 `Root*` 动作；`Effect` 增 `RootInstall/RootRestore/RootModules*`。
2. **后端**：搬 `root.rs`（先跑通 InstallKernelSu + Restore，跳过 latest/Magisk），`modules.rs`（先只读列表）。
3. **页面**：先做 `Screen::Root`（真实状态 + KMI 列表 + 写入按钮 + 进度），再 `Modules`/`ModuleInfo`，最后 `Magisk`/`ChooseKo`。
4. **自动补丁**：更新合并后/写 boot 后按槽位补丁；`auto_root` 三选一；互斥与 stock 恢复。
5. **资产核对**：出包确认 ramdisk < 100 MiB；KMI 默认由内核 6.6.162 + Android 17 选中 `android15-6.6`。

## 当前阻塞

本会话上下文已接近上限，第 2 步起是 ~1.5k 行跨 crate 合并，继续下去有把主树编译搞坏、且没有余量修复的风险。建议在新会话按此清单从第 1 步继续；裁剪版 `skyward-root` 与补丁已经提交，可直接续。
