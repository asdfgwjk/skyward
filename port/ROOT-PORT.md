# 移植 Root 安装器（Kinaxie/skyward `974fdf43`）

## 源（已下载）
`/root/a2/kinaxie/skyward-main`

## 状态：五步全部合入，出包完成（未上机）

| 步 | 内容 | 结果 |
|---|---|---|
| 1 | 类型与状态：`KernelSuStatus`/`KmiRow`/`KernelSuStage`/`KernelSuEnd`/`KernelSuJob`/`MagiskStatus`/`ModuleRow`，`State` 字段，`Confirm`/`Action`/`Effect` 新增 | ✅ |
| 2 | 后端：`crates/skyward/src/root.rs`（854 行，含 InstallKernelSu、Latest、Restore、Magisk 全套）与 `modules.rs`（433 行，含 zip 安装 worker） | ✅ |
| 3 | 页面：`Root`（hub）、`KernelSu`、`KernelSuKmi`、`KernelSuModule`、`Magisk`、`Modules`、`ModuleInfo`、`ChooseKo` | ✅ |
| 4 | 自动补丁：更新写完一个 slot 后按 `auto_root` 用已装 root 补丁该 slot，补丁完成才允许重启；`Flash` boot/init_boot 同样处理 | ✅ |
| 5 | 出包：ramdisk 86,581,962 B < 100 MiB；KMI 默认 `android15-6.6`（内核 6.6.163），目标 `init_boot` | ✅ |

## 与源清单的差异

1. `skyward-root::manager()/magisk()` 保持 `Option`（不随包带 APK）。`root.rs` 改为从存储读管理器：
   - `/sdcard/Skyward/KernelSU.apk`、`/sdcard/Download/Skyward/KernelSU.apk`、`/sdcard/Download/KernelSU.apk`
   - Magisk 同理，`Magisk.apk` 三者之一；Magisk 的 boot patcher 本体也从该 APK 解出。
   - 找不到 KernelSU 管理器仍会装 root，只是不写管理器 APK；找不到 Magisk APK 则 Magisk 安装直接报错并说明放哪里。页面注记已写进 15 种语言。
2. `AutoRoot` 未改成枚举，仍用原有的 `usize`（0 无 / 1 KernelSU / 2 Magisk），页面与状态改动更小。
3. 旧的 `Screen::RootModules` 由 `Screen::Modules` 取代；旧 `pages::root_modules_list`、`Action::ToggleModule` 已删除。
4. 模块安装入口在文件页（zip →「安装为模块」），与 Kinaxie 相同；`modules::install` 按已装 root 选 `ksud module install` 或 `magisk --install-module`。
5. `skyward-install/src/image.rs` 恢复 `ramdisk_holds`（探测 `kernelsu.ko`、`.backup/.magisk`），`device_config` 改为共用 `in_ramdisk`。
6. 15 个语言文件新增 `kernel_su`/`magisk`/`modules`/`root` 表与 `local.avb_on/off`，并删掉被取代的 `page.root_*` 键。

## 验证

```
cargo test -p skyward-ui        # 395 passed
cargo test -p skyward           # 7 + 2 + 1 passed
cargo clippy --workspace --all-targets -- -D warnings
ANDROID_NDK_HOME=/root/ndk/android-ndk-r29 \
  cargo clippy --workspace --all-targets --target aarch64-linux-android -- -D warnings
```

`cargo test --workspace` 里 `skyward-backup` 的 2 个用例在本机沙箱因临时目录权限（EACCES）失败，与 Root 改动无关。

## 产物

```
port/skyward-plq110-0.5.2-root.img   104857600 B
sha256 f8f4f9edfe9db365194229fd590d71d1ce58dabaee8eb1dc55c457b65cf0ab8c
```

ramdisk 86,583,153 B，`system/bin/recovery` 20,728,168 B（含 8 个 KMI + ksud），另带 7-Zip（`system/bin/7zz`、`7z` 链接与许可）。
`skyward/device.toml` 与 `devices/PLQ110.toml` 逐字节相同。

## 上机要确认的

1. Root 页：KernelSU 未装、KMI 默认 `android15-6.6`、目标 `init_boot`（这台是 init_boot 机型）。
2. 把 `KernelSU.apk` 放到 `/sdcard/Skyward/`，写入 KernelSU；确认 `/data/media/0/Skyward/root/kernelsu.conf` 与备份镜像生成，重启后 KernelSU 管理器显示已安装。
3. 模块页：列表、开关、卸载标记；文件页 zip 的「安装为模块」。
4. Magisk 页（需 `Magisk.apk`）：写入/恢复。
5. 更新页：写完更新勾选「安装后自动补丁」，确认补丁在重启前完成且新槽位能起。
6. 恢复 stock：Root 页出现「恢复原厂 boot」并写回后，KernelSU 消失。

## 上机日志（2026-12-08）

首台测试机（PLQ110，ColorOS 17 / Android 17，内核 6.6.163）刷入后：

- 能进 Skyward，解密、WLAN、截图、录屏、控制中心均正常；`recovery.log` 依次记录
  mount、decrypt、WLAN 起来、截图保存、录屏目录。
- 该机内核**已内置 KernelSU v1.8.1（LingLuo 构建）**，recovery 启动时它就在
  `do_initcalls` 里跑；`/data/adb/ksud post-fs-data` 在 recovery 里因 /data 还没解密
  会报“找不到”，随后 Skyward 解密 /data 后正常。此类机器再往 boot/init_boot 写
  KernelSU 会在下次启动得到两个 KernelSU，因此 `install_inner` 现在会先查
  `/sys/module/kernelsu`、`/sys/kernel/ksu` 与 `/proc/kallsyms`，发现内核自带就
  拒绝并说明只差管理器 APK；Root 页同时把它显示为“已安装 / 内置”，不再画写入条。
  写入检查只针对**当前槽位**：OTA 写到另一个槽位时，新槽位的内核尚未运行，
  auto-root 仍可用 `ksud` 把 KernelSU 写进它的 init_boot。
- `recovery.log` 曾出现一次 `recovery failed: read /sys/class/udc/a600000.dwc3/state`
  后自重启（发生在 USB 控制器切到 host、UDC 目录消失时）。`usb_link` 现在把
  “控制器目录不在”当作未接电脑（`Unplugged`），不再让页面循环退出。

- 熄屏后再按电源键点亮，原先回到熄屏前的页面（截图里是控制中心），锁屏页不再出现。
  现在点亮时先回主页，再把 `Screen::Lock` 压上：锁屏的时钟/日期/电量照旧，向上滑
  直接回主页（控制中心不会留在下面）；若下面是尚未解密的 `Decrypt` 页，则仍回该页
  以便输密码。双击亮屏走同一个电源键路径，也一并生效。闹钟/充电完成等由工作主动
  点亮的情形不压锁屏，仍显示结果页。
- WLAN MAC 仍读不到 `/persist/wlan_mac.bin`，退回按序列号生成的
  `02:cf:7f:55:be:b1`（本地管理地址）。保存的 `CMCC-301-5G` 当时不在扫描结果里，
  列表中有其它 5G 网络，暂按“路由器不在范围/DFS 信道”处理，未改代码。

- WLAN 列表在密集环境里会超过原来三屏高的画布，底部几项画不出来也滚不到。现在
  页面先按三屏布局量出内容高度，超过时按实际高度重排一次；60 个网络的列表已验证
  能滚到最后一行和「添加网络」。
- 控制中心亮度条的触摸区原先从卡片左缘起，比实际滑轨宽一个内缩、且把卡片高度
  当成滑枕直径，拖动时滑枕和手指错位。触摸区改成和画出的滑轨逐像素重合后，
  按在滑枕上不动、拖到哪滑枕到哪。
- 控制中心顶部原先留一条只有返回箭头的空条，和参考图不一致。现在去掉空条和
  返回箭头，从状态栏下直接是时间、日期、网络名（关闭仍可上滑，或按返回键）。

- 控制中心里的「截图」原先只是拍图，面板不收回。现在先收起控制中心，重画下面那一页后再保存，
  照片是下面那一页；电源+音量下键的截图不受影响。
- 控制中心完全拉下后状态栏原先仍压在最上面。现在 `Screen::Control` 显示时不画状态栏
  （时钟、日期、网络名由控制中心自己从顶部写），部分下拉时仍保留，松手进入控制中心
  后隐藏。

- 控制中心的图标卡片原先左右各比下面的亮度条/设备状态卡多 6dp，三张卡的边对不齐。
  现在图标卡片与它们同用 `margin` 左右边；标记 1、2 的横线等长。
- WLAN：系统能连、recovery 扫不到的那个 `CMCC-301-5G` 是隐藏 SSID 或走 DFS 信道。
  两处改动一起上：
  1. `devices/PLQ110.toml` 增加 `[wlan] country = "CN"`，`wpa_supplicant.conf` 写入
     `country=CN`。系统是从 modem 拿到国家码才打开 5GHz DFS/149-165 信道的，recovery
     原先没有这一步，只剩世界域。
  2. 扫描里出现空 SSID（隐藏网络）且没有任何已保存网络在列表里时，按名字尝试最近使用
     的已保存网络（`scan_ssid=1`），不再要求它先出现在扫描结果中。
  这两项都还没上机确认；若仍扫不到，recovery 的 adb 里跑
  `wpa_cli -i wlan0 -p /tmp/skyward/wifi/sockets scan_results` 和 `iw reg get` 发我。
